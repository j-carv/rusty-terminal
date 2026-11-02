# Engine test (Windows host): the same as scripts/test-luau-engine.sh. Builds target\mods\rusty-luau.dll
# (scripts\build-luau.ps1, cached), compiles mods\engine\test_engine.cpp with MinGW-w64 g++ and runs it
# next to the DLL, so the test loads the DLL the way rterm.exe does. Without g++ it says so and passes:
# the DLL itself still builds with MSVC (build-luau.ps1), and the engine test is MinGW only.
# Usage: scripts\test-luau-engine.ps1
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$Out = Join-Path $Root 'target\mods'

& "$PSScriptRoot\build-luau.ps1"
if ($LASTEXITCODE -ne 0) { Write-Host "test-luau-engine: build failed (exit $LASTEXITCODE)"; exit $LASTEXITCODE }

if (-not (Get-Command g++ -ErrorAction SilentlyContinue)) {
    Write-Host 'test-luau-engine: SKIP (g++ not on PATH; the engine test is built with MinGW-w64)'
    exit 0
}
& g++ -O1 -std=c++17 -Wall -Wextra -Werror -static-libgcc -static-libstdc++ `
    -I "$Root\mods\engine" "$Root\mods\engine\test_engine.cpp" -o "$Out\test_engine.exe"
if ($LASTEXITCODE -ne 0) { Write-Host "test-luau-engine: compile failed (exit $LASTEXITCODE)"; exit $LASTEXITCODE }

# The DLL sits next to the test program, so LoadLibrary finds it by its bare name.
Push-Location $Out
try {
    & .\test_engine.exe rusty-luau.dll
    $rc = $LASTEXITCODE
} finally {
    Pop-Location
}
if ($rc -ne 0) { Write-Host "test-luau-engine: FAILED (exit $rc)"; exit $rc }
Write-Host 'test-luau-engine: PASS'
exit 0
