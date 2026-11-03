# Monta o instalador MSI do Rusty no Windows, com WiX Toolset v3 (candle + light). Twin de scripts/build-msi.sh:
# mesma tabela de versoes, mesmo installer\rusty.wxs, mesmo resultado (ver docs\INSTALL.md, "Instalador MSI").
#
# Uso:  scripts\build-msi.ps1 -Version 0.1.0-alpha.1 [-StageDir <pacote>] [-OutFile <saida.msi>]
#       scripts\build-msi.ps1 -Version 0.1.0-alpha.1 -ProductVersionOnly
#
# Padrao: pacote = target\release-stage\rusty-<versao>-windows-x64 (o que package-release.ps1 monta);
# saida = dist\rusty-<versao>-windows-x64.msi.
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
    [string]$OutFile,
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
& $candle @candleArgs
if ($LASTEXITCODE -ne 0) { Fail "candle falhou (codigo $LASTEXITCODE)" }
& $light -nologo -out $OutFile $obj
if ($LASTEXITCODE -ne 0) { Fail "light falhou (codigo $LASTEXITCODE)" }
if (-not (Test-Path -LiteralPath $OutFile -PathType Leaf)) { Fail "o MSI nao foi gerado: $OutFile" }
Write-Host "build-msi: $OutFile ($((Get-Item -LiteralPath $OutFile).Length) bytes)"
exit 0
