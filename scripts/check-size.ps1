# Falha se o rterm.exe de release tiver 1 MB (1048576 bytes) ou mais, ou se o rusty-utils.exe
# (comandos Unix, utils\) tiver 1,5 MB (1572864 bytes) ou mais. O rterm.exe tambem avisa (sem
# falhar) acima de 900 KiB (921600 bytes). Mesma regra de check-size.sh.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. "$PSScriptRoot\lib.ps1"

$rel = Get-ReleaseDir $root
$exe = Get-RtermExe $root
$utilsExe = if ($env:UTILS_EXE) { $env:UTILS_EXE } else { "$rel\rusty-utils.exe" }
$limit = 1048576
$warn = 921600
$utilsLimit = 1572864

$script:status = 0
function Test-Size([string]$Name, [string]$Path, [long]$Limit, [long]$Warn) {
    if (-not (Test-Path $Path)) {
        Write-Host "check-size: $Path nao existe (rode o build release)"
        $script:status = 1
        return
    }
    $size = (Get-Item $Path).Length
    Write-Host "check-size: $Name $size bytes (limite < $Limit)"
    if ($size -ge $Limit) { $script:status = 1 }
    if ($Warn -gt 0 -and $size -gt $Warn) {
        Write-Host "check-size: AVISO: $Name passou de $Warn bytes (900 KiB); o limite duro continua $Limit"
    }
}
Test-Size 'rterm.exe' $exe $limit $warn
Test-Size 'rusty-utils.exe' $utilsExe $utilsLimit 0
# DLLs carregadas ao lado do rterm.exe (docs\MODS.md, docs\MODAL-UI.md): so informam, sem limite.
$dllDir = Split-Path -Parent $exe
foreach ($dll in @('rusty_mods.dll', 'rusty_ui.dll')) {
    $dllPath = Join-Path $dllDir $dll
    if (Test-Path -LiteralPath $dllPath -PathType Leaf) {
        Write-Host "check-size: $dll $((Get-Item -LiteralPath $dllPath).Length) bytes (informativo, sem limite)"
    } else {
        Write-Host "check-size: $dll nao existe (informativo; rode cargo build --release --workspace)"
    }
}
exit $script:status
