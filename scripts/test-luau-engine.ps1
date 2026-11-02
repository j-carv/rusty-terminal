# Engine test para Windows nativo: o mesmo que scripts/test-luau-engine.sh (que roda sob Wine).
# Constroi target\mods\rusty-luau.dll com build-luau.ps1 (em cache), compila mods\engine\test_engine.cpp
# com MinGW-w64 g++ (ou MSVC cl, se g++ nao estiver no PATH, como em build-luau.ps1) e roda o teste ao
# lado da DLL. O teste carrega a DLL com LoadLibrary + GetProcAddress, como o rterm.exe fara.
# Codigo 0 = todas as checagens passaram.
#
# Usage: scripts\test-luau-engine.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root 'target\mods'
$src = Join-Path $root 'mods\engine\test_engine.cpp'
$inc = Join-Path $root 'mods\engine'
$exe = Join-Path $out 'test_engine.exe'

& "$PSScriptRoot\build-luau.ps1"
if ($LASTEXITCODE -ne 0) { Write-Host "test-luau-engine: FAILED (build-luau.ps1, codigo $LASTEXITCODE)"; exit 1 }

New-Item -ItemType Directory -Force -Path $out | Out-Null
$gxx = Get-Command g++ -ErrorAction SilentlyContinue
$cl = Get-Command cl -ErrorAction SilentlyContinue
if ($gxx) {
    & g++ -O1 -std=c++17 -Wall -Wextra -Werror -static-libgcc -static-libstdc++ "-I$inc" $src -o $exe
} elseif ($cl) {
    & cl /nologo /O1 /EHsc /std:c++17 /W3 /WX "/I$inc" $src "/Fe$exe" "/Fo$out\test_engine.obj"
} else {
    Write-Host 'test-luau-engine: FAILED (nem g++ (MinGW-w64) nem cl (MSVC) no PATH)'
    exit 1
}
if ($LASTEXITCODE -ne 0) { Write-Host "test-luau-engine: FAILED (compilar o teste, codigo $LASTEXITCODE)"; exit 1 }

# A DLL fica ao lado do programa de teste: LoadLibrary acha pelo nome simples.
Push-Location $out
try {
    & $exe rusty-luau.dll
    $rc = $LASTEXITCODE
} finally {
    Pop-Location
}
if ($rc -ne 0) { Write-Host "test-luau-engine: FAILED (exit $rc)"; exit $rc }
Write-Host 'test-luau-engine: PASS'
exit 0
