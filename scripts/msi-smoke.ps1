# Teste de fumaca do instalador MSI num Windows de verdade (job msi-smoke de .github/workflows/ci.yml, nao bloqueante).
#
# Uso:  scripts\msi-smoke.ps1 -Msi dist\rusty-<versao>-windows-x64.msi [-LogDir target\msi-smoke]
#
# Instala por usuario (msiexec /qn), confere arquivos, registro, atalho, PATH e os executaveis, desinstala e
# confere a remococao. Todos os logs do msiexec e a saida dos testes vao para -LogDir (o CI os envia como artefato
# quando algo falha). Sai com 1 se alguma checagem falhar. Nao mexe em nada fora de %LOCALAPPDATA%\Programs\Rusty,
# HKCU e a pasta Programas do Menu Iniciar.
param(
    [Parameter(Mandatory = $true)][string]$Msi,
    [string]$LogDir
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $LogDir) { $LogDir = "$root\target\msi-smoke" }
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null
. "$PSScriptRoot\lib.ps1"

$script:Failed = 0
function Check([string]$Name, [bool]$Ok, [string]$Detail = '') {
    if ($Ok) {
        Write-Host "PASS  $Name"
    } else {
        Write-Host "FAIL  $Name  $Detail"
        $script:Failed++
    }
}

$msiPath = (Resolve-Path -LiteralPath $Msi).ProviderPath
$dir = Join-Path $env:LOCALAPPDATA 'Programs\Rusty'
$startLnk = Join-Path ([Environment]::GetFolderPath('Programs')) 'Rusty.lnk'
$ctxKeys = @(
    'Software\Classes\Directory\shell\Rusty',
    'Software\Classes\Directory\Background\shell\Rusty',
    'Software\Classes\Drive\shell\Rusty'
)
$required = @(
    'rterm.exe', 'rusty-config.exe', 'rusty-luau.dll', 'rusty_mods.dll', 'rusty_ui.dll', 'config.example.ini', 'VERSION.txt',
    'bin\rusty-prompt.exe', 'bin\rusty-utils.exe', 'bin\ls.exe', 'bin\grep.exe', 'rusty-unix.ps1',
    'shell\rusty-init.ps1', 'docs\INSTALL.md', 'docs\mods-template\hello\mod.ini'
)

function Get-UserPath {
    return [Environment]::GetEnvironmentVariable('Path', 'User')
}

function Test-OnPath([string]$Folder) {
    $want = $Folder.TrimEnd('\')
    foreach ($e in @((Get-UserPath) -split ';' | Where-Object { $_ -ne '' })) {
        if ($e.TrimEnd('\') -ieq $want) { return $true }
    }
    return $false
}

function Get-RegDefault([string]$SubKey) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($SubKey)
    if (-not $key) { return $null }
    try { return [string]$key.GetValue('') } finally { $key.Close() }
}

function Test-RegKey([string]$SubKey) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($SubKey)
    if ($key) { $key.Close(); return $true }
    return $false
}

function Invoke-Msi([string[]]$Arguments, [string]$Log) {
    $p = Start-Process -FilePath 'msiexec.exe' -ArgumentList $Arguments -Wait -PassThru
    return $p.ExitCode
}

# Quando o msiexec falha, mostra (e grava em $LogDir\msi-failure.txt, que vai no artefato) a acao que falhou: as
# linhas "Return value 3" com as 20 linhas antes de cada uma, e as linhas "Error NNNN". Limitado para caber no log do CI.
function Save-MsiFailure([string]$Log, [string]$Label) {
    if (-not (Test-Path -LiteralPath $Log -PathType Leaf)) {
        Write-Host "msi-smoke: sem log de $Label ($Log)"
        return
    }
    $lines = @(Get-Content -LiteralPath $Log)
    $report = New-Object System.Collections.Generic.List[string]
    $report.Add("msi-smoke: falha em $Label; $($lines.Count) linhas em $Log")
    $hits = New-Object System.Collections.Generic.List[int]
    $errs = New-Object System.Collections.Generic.List[string]
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -match 'Return value 3') { $hits.Add($i) }
        if ($lines[$i] -match 'Error \d{4}') { $errs.Add($lines[$i]) }
    }
    if ($hits.Count -eq 0) { $report.Add('msi-smoke: nenhuma linha "Return value 3" no log') }
    foreach ($h in @($hits | Select-Object -First 3)) {
        $report.Add("---- Return value 3 na linha $($h + 1) (com as 20 linhas antes) ----")
        for ($i = [Math]::Max(0, $h - 20); $i -le [Math]::Min($lines.Count - 1, $h + 3); $i++) { $report.Add($lines[$i]) }
    }
    $report.Add("---- linhas 'Error NNNN': $($errs.Count) (as 30 primeiras) ----")
    foreach ($e in @($errs | Select-Object -First 30)) { $report.Add($e) }
    $report | Set-Content -LiteralPath "$LogDir\msi-failure.txt" -Encoding UTF8
    foreach ($r in @($report | Select-Object -First 150)) { Write-Host "        $r" }
}

if (Test-Path -LiteralPath $dir) {
    Write-Host "msi-smoke: $dir ja existe; desinstale o Rusty antes (este teste precisa de uma maquina limpa)"
    exit 1
}

# ---- instalar
$installLog = "$LogDir\msi-install.log"
$code = Invoke-Msi @('/i', "`"$msiPath`"", '/qn', '/l*v', "`"$installLog`"") $installLog
Check 'msiexec /i /qn termina com 0 (ou 3010)' ($code -eq 0 -or $code -eq 3010) "codigo $code (log: $installLog)"
if ($code -ne 0 -and $code -ne 3010) {
    Save-MsiFailure $installLog 'msiexec /i'
    Write-Host "msi-smoke: instalacao falhou; ultimas linhas do log:"
    Get-Content -LiteralPath $installLog -Tail 40 | ForEach-Object { Write-Host "        $_" }
    exit 1
}

foreach ($rel in $required) {
    Check "arquivo instalado: $rel" (Test-Path -LiteralPath (Join-Path $dir $rel) -PathType Leaf)
}
Check 'menu de contexto: Directory, Background e Drive' (@($ctxKeys | Where-Object { -not (Test-RegKey $_) }).Count -eq 0)
foreach ($k in $ctxKeys) {
    Check "menu de contexto: texto em $k" ((Get-RegDefault $k) -eq 'Open in Rusty') (Get-RegDefault $k)
    $cmd = Get-RegDefault "$k\command"
    Check "menu de contexto: comando em $k\command usa --cmd" ($cmd -like '*rterm.exe" --cmd "powershell.exe *') $cmd
}
Check 'Menu Iniciar: Rusty.lnk' (Test-Path -LiteralPath $startLnk -PathType Leaf) $startLnk
Check 'Area de Trabalho: sem atalho (feature desligada por padrao)' (-not (Test-Path -LiteralPath (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Rusty.lnk')))
Check 'PATH do usuario: pasta de instalacao' (Test-OnPath $dir)
Check 'PATH do usuario: bin' (Test-OnPath (Join-Path $dir 'bin'))
# Convencao (installer/rusty.wxs e scripts/install.ps1): o valor e a pasta de instalacao como o Windows Installer
# escreve [INSTALLDIR], com a barra final (C:\...\Rusty\). A comparacao ignora a barra final e a caixa; valor
# ausente ou apontando para outra pasta continua falhando.
$regItem = Get-ItemProperty -Path 'HKCU:\Software\Rusty' -Name InstallDir -ErrorAction SilentlyContinue
$regInstallDir = if ($regItem) { [string]$regItem.InstallDir } else { '' }
Check 'HKCU\Software\Rusty: InstallDir' ($regInstallDir -ne '' -and $regInstallDir.TrimEnd('\') -ieq $dir.TrimEnd('\')) "valor '$regInstallDir', esperado '$dir'"

# ---- os programas rodam
$rterm = Join-Path $dir 'rterm.exe'
$measure = Invoke-Rterm $rterm '--measure-ram 500' $null 60000
Check 'rterm.exe --measure-ram 500 termina com 0' ($measure.ExitCode -eq 0) "codigo $($measure.ExitCode)"
Check 'rterm.exe --measure-ram imprime working_set_kb' ($measure.Out -match 'working_set_kb=') $measure.Err
$version = (Get-Item -LiteralPath $rterm).VersionInfo.ProductVersion
Check 'rterm.exe: versao 0.1.x no recurso de versao' ($version -like '0.1.*') $version
$utilsOut = & (Join-Path $dir 'bin\rusty-utils.exe') --version 2>&1
Check 'rusty-utils.exe --version' ($LASTEXITCODE -eq 0 -and "$utilsOut" -like 'rusty-utils *') "$utilsOut"
# --help e --version valem para todo comando (utils/src/help.rs): a conferencia so pede a forma da saida.
$lsOut = & (Join-Path $dir 'bin\ls.exe') --help 2>&1
Check 'bin\ls.exe (copia do rusty-utils) roda: --help imprime "usage: ls"' ($LASTEXITCODE -eq 0 -and "$lsOut" -like 'usage: ls*') "$lsOut"
$lsVer = & (Join-Path $dir 'bin\ls.exe') --version 2>&1
Check 'bin\ls.exe --version imprime "ls (rusty-utils) <versao>"' ($LASTEXITCODE -eq 0 -and "$lsVer" -like 'ls (rusty-utils) *') "$lsVer"

# ---- desinstalar
$uninstallLog = "$LogDir\msi-uninstall.log"
$code = Invoke-Msi @('/x', "`"$msiPath`"", '/qn', '/l*v', "`"$uninstallLog`"") $uninstallLog
Check 'msiexec /x /qn termina com 0 (ou 3010)' ($code -eq 0 -or $code -eq 3010) "codigo $code (log: $uninstallLog)"
if ($code -ne 0 -and $code -ne 3010) { Save-MsiFailure $uninstallLog 'msiexec /x' }
Check 'desinstalado: rusty_ui.dll (modal de configuracao) removida' (-not (Test-Path -LiteralPath (Join-Path $dir 'rusty_ui.dll')))
Check 'desinstalado: pasta de instalacao sumiu' (-not (Test-Path -LiteralPath $dir))
Check 'desinstalado: menu de contexto removido' (@($ctxKeys | Where-Object { Test-RegKey $_ }).Count -eq 0)
Check 'desinstalado: Rusty.lnk removido' (-not (Test-Path -LiteralPath $startLnk))
Check 'desinstalado: PATH sem a pasta de instalacao' (-not (Test-OnPath $dir))
$leftover = Get-ItemProperty -Path 'HKCU:\Software\Rusty' -Name InstallDir -ErrorAction SilentlyContinue
Check 'desinstalado: HKCU\Software\Rusty sem o valor InstallDir' (-not $leftover)

Write-Host "msi-smoke: $($script:Failed) FAIL (logs em $LogDir)"
if ($script:Failed -gt 0) { exit 1 }
exit 0
