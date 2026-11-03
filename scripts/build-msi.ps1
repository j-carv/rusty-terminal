# Monta o instalador MSI do Rusty no Windows, com WiX Toolset v3 (candle + light). Twin de scripts/build-msi.sh:
# mesma tabela de versoes, mesmo installer\rusty.wxs, mesmo resultado (ver docs\INSTALL.md, "Instalador MSI").
#
# Uso:  scripts\build-msi.ps1 -Version 0.1.0-alpha.1 [-StageDir <pacote>] [-OutFile <saida.msi>] [-LogDir <pasta>] [-v]
#       scripts\build-msi.ps1 -Version 0.1.0-alpha.1 -ProductVersionOnly
#
# Padrao: pacote = target\release-stage\rusty-<versao>-windows-x64 (o que package-release.ps1 monta);
# saida = dist\rusty-<versao>-windows-x64.msi (tambem aceita -out, o nome do -OutFile).
# Logs: a saida inteira do candle e do light vai para o console e para <LogDir>\candle.log e <LogDir>\light.log.
# LogDir padrao = target\msi-smoke, criada antes de qualquer passo do WiX: o CI envia essa pasta como artefato
# quando o MSI falha (ver .github\workflows\ci.yml). -v (WiX -v) torna o candle e o light verbosos, para o
# diagnostico de um ICE ou de um erro de compilacao.
#
# WiX v3: candle.exe e light.exe do PATH ou de "C:\Program Files (x86)\WiX Toolset v3.*\bin". Se nao houver,
# instala o WiX Toolset 3 com o Chocolatey (choco install wixtoolset -y, que traz a serie 3.x; o pacote
# "wix" do Chocolatey e o WiX 4+, com outro esquema, e nao serve aqui). O runner windows-latest tem o
# Chocolatey. Sem administrador a instalacao falha: instale o WiX Toolset 3 manualmente.
#
# A versao do MSI (a.b.c.d) segue a mesma tabela de scripts\build-msi.sh: X.Y.Z -> .300; alpha.k -> .k;
# beta.k -> .(100+k); rc.k -> .(200+k); k de 1 a 99.
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$StageDir,
    [Alias('out')][string]$OutFile,
    [string]$LogDir,
    [Alias('v')][switch]$WixVerbose,
    [switch]$ProductVersionOnly
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Fail([string]$Message) {
    throw "build-msi: $Message"
}

# a.b.c.d do MSI a partir da versao semver (tabela no cabecalho). Lanca erro para formatos fora da tabela.
function Get-ProductVersion([string]$Ver) {
    if ($Ver -match '^(\d+\.\d+\.\d+)$') {
        return "$($Matches[1]).300"
    }
    if ($Ver -match '^(\d+\.\d+\.\d+)-(alpha|beta|rc)\.(\d+)$') {
        $base = $Matches[1]
        $kind = $Matches[2]
        $k = [int]$Matches[3]
        if ($k -lt 1 -or $k -gt 99) { Fail "numero de pre-release fora de 1..99 em $Ver" }
        if ($kind -eq 'alpha') { $n = $k }
        elseif ($kind -eq 'beta') { $n = 100 + $k }
        else { $n = 200 + $k }
        return "$base.$n"
    }
    Fail "versao invalida: $Ver (formato X.Y.Z ou X.Y.Z-alpha.N / -beta.N / -rc.N)"
}

if ($ProductVersionOnly) {
    Write-Output (Get-ProductVersion $Version)
    exit 0
}

$Name = "rusty-$Version-windows-x64"
# A pasta de logs existe antes de qualquer passo do WiX (o CI envia target\msi-smoke como artefato se falhar).
if (-not $LogDir) { $LogDir = "$root\target\msi-smoke" }
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null
$LogDir = (Resolve-Path -LiteralPath $LogDir).ProviderPath
if (-not $StageDir) { $StageDir = "$root\target\release-stage\$Name" }
if (-not $OutFile) { $OutFile = "$root\dist\$Name.msi" }
$pv = Get-ProductVersion $Version
$wxs = "$root\installer\rusty.wxs"
if (-not (Test-Path -LiteralPath $StageDir -PathType Container)) { Fail "falta a pasta do pacote: $StageDir (rode scripts\package-release.ps1 antes)" }
if (-not (Test-Path -LiteralPath $wxs -PathType Leaf)) { Fail "falta $wxs" }
$StageDir = (Resolve-Path -LiteralPath $StageDir).ProviderPath

# Os arquivos que o .wxs referencia tem de estar no pacote.
$text = Get-Content -LiteralPath $wxs -Raw
$refs = @([regex]::Matches($text, 'StageDir\)/([^"]+)') | ForEach-Object { $_.Groups[1].Value } | Sort-Object -Unique)
foreach ($rel in $refs) {
    $path = Join-Path $StageDir ($rel.Replace('/', '\'))
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { Fail "falta no pacote: $rel (ver scripts\package-release.ps1)" }
}

# Roda candle ou light: a saida inteira vai para o console e para $LogFile (o codigo de saida volta no retorno).
# ErrorActionPreference fica em Continue so aqui: com Stop, o PowerShell 5.1 trata cada linha que o WiX escreve
# no stderr como erro e para no meio da compilacao.
function Invoke-Wix([string]$Exe, [string[]]$ToolArgs, [string]$LogFile) {
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $lines = @(& $Exe @ToolArgs 2>&1 | ForEach-Object { "$_" })
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prev
    }
    $lines | ForEach-Object { Write-Host $_ }
    $utf8 = New-Object -TypeName Text.UTF8Encoding -ArgumentList $false
    [IO.File]::WriteAllLines($LogFile, [string[]]$lines, $utf8)
    return $code
}

# WiX v3: PATH, depois a instalacao padrao (a serie 3.x mais nova).
function Find-WixTool([string]$Tool) {
    $cmd = Get-Command "$Tool.exe" -CommandType Application -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $dirs = @(Get-ChildItem -Path 'C:\Program Files (x86)\WiX Toolset v3.*\bin' -Directory -ErrorAction SilentlyContinue |
        Sort-Object -Property Name -Descending)
    foreach ($d in $dirs) {
        $p = Join-Path $d.FullName "$Tool.exe"
        if (Test-Path -LiteralPath $p -PathType Leaf) { return $p }
    }
    return $null
}

$candle = Find-WixTool 'candle'
$light = Find-WixTool 'light'
if (-not $candle -or -not $light) {
    Write-Host 'build-msi: WiX Toolset v3 nao encontrado; instalando com o Chocolatey (choco install wixtoolset)'
    $choco = Get-Command 'choco.exe' -CommandType Application -ErrorAction SilentlyContinue
    if (-not $choco) { Fail 'WiX Toolset v3 nao encontrado e o Chocolatey nao esta no PATH (instale o WiX Toolset 3 de https://wixtoolset.org)' }
    & $choco.Source install wixtoolset -y --no-progress
    if ($LASTEXITCODE -ne 0) { Fail "choco install wixtoolset falhou (codigo $LASTEXITCODE)" }
    $candle = Find-WixTool 'candle'
    $light = Find-WixTool 'light'
    if (-not $candle -or -not $light) { Fail 'WiX Toolset v3 instalado, mas candle.exe/light.exe nao foram encontrados' }
}
Write-Host "build-msi: $Name -> ProductVersion $pv (candle/light: $candle)"

New-Item -ItemType Directory -Force -Path "$root\target\msi" | Out-Null
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $OutFile) | Out-Null
$obj = "$root\target\msi\rusty.wixobj"
Remove-Item -LiteralPath $OutFile -Force -ErrorAction SilentlyContinue

$candleArgs = @(
    '-nologo', '-arch', 'x64', '-dWixlBuild=0',
    "-dStageDir=$StageDir", "-dRepoRoot=$root", "-dProductVersion=$pv",
    '-out', $obj, $wxs
)
if ($WixVerbose) { $candleArgs = @('-v') + $candleArgs }
Write-Host "build-msi: candle -> $LogDir\candle.log"
$code = Invoke-Wix $candle $candleArgs "$LogDir\candle.log"
if ($code -ne 0) { Fail "candle falhou (codigo $code; log: $LogDir\candle.log)" }

$lightArgs = @('-nologo', '-out', $OutFile, $obj)
if ($WixVerbose) { $lightArgs = @('-v') + $lightArgs }
Write-Host "build-msi: light -> $LogDir\light.log"
$code = Invoke-Wix $light $lightArgs "$LogDir\light.log"
if ($code -ne 0) { Fail "light falhou (codigo $code; log: $LogDir\light.log)" }
if (-not (Test-Path -LiteralPath $OutFile -PathType Leaf)) { Fail "o MSI nao foi gerado: $OutFile" }
Write-Host "build-msi: $OutFile ($((Get-Item -LiteralPath $OutFile).Length) bytes)"
exit 0
