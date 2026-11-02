# Builds target\mods\rusty-luau.dll: the same as scripts/build-luau.sh, for a Windows host.
# Uses MinGW-w64 g++ when it is on PATH; otherwise MSVC cl (run from a Developer prompt).
# Cached: rebuilds only when vendor\luau, mods\engine\shim.cpp, mods\engine\rusty_luau.h or this
# script change (the stamp is target\mods\rusty-luau.stamp). -Force rebuilds anyway.
# The ABI is mods\engine\rusty_luau.h. Not part of the cargo build.
#
# Usage: scripts\build-luau.ps1 [-Force]
param([switch]$Force)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$Out = Join-Path $Root 'target\mods'
$Dll = Join-Path $Out 'rusty-luau.dll'
$Stamp = Join-Path $Out 'rusty-luau.stamp'
$Vendor = Join-Path $Root 'vendor\luau'
$Shim = Join-Path $Root 'mods\engine\shim.cpp'
$Header = Join-Path $Root 'mods\engine\rusty_luau.h'
New-Item -ItemType Directory -Force -Path $Out | Out-Null

# The stamp: hashes of every input, plus the compiler in use.
$gxx = Get-Command g++ -ErrorAction SilentlyContinue
$cl = Get-Command cl -ErrorAction SilentlyContinue
$inputs = @(Get-ChildItem -Path $Vendor -Recurse -File) + @(Get-Item $Shim, $Header, $PSCommandPath)
$lines = @($inputs | Sort-Object FullName | ForEach-Object {
        (Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash + ' ' + $_.FullName.Substring($Root.Length)
    })
if ($gxx) { $lines += (& g++ --version | Select-Object -First 1) } elseif ($cl) { $lines += 'cl' }
$bytes = [Text.Encoding]::UTF8.GetBytes(($lines -join "`n"))
$stampNow = ([BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($bytes))).Replace('-', '')

if (-not $Force -and (Test-Path $Dll) -and (Test-Path $Stamp) -and ((Get-Content $Stamp -Raw).Trim() -eq $stampNow)) {
    $size = (Get-Item $Dll).Length
    Write-Host "build-luau: up to date ($size bytes)"
    exit 0
}

# The VM, the compiler and what they need (Ast, Bytecode, Common) plus the shim.
$sources = @(Get-ChildItem -Path $Vendor -Filter *.cpp -Recurse | Where-Object { $_.DirectoryName -like '*\src' } |
        ForEach-Object { $_.FullName }) + $Shim
$includes = @('VM', 'Common', 'Ast', 'Bytecode', 'Compiler') | ForEach-Object { Join-Path $Vendor "$_\include" }
$tmp = "$Dll.tmp"
Remove-Item -Force -ErrorAction SilentlyContinue $tmp

if ($gxx) {
    $incArgs = $includes | ForEach-Object { "-I$_" }
    & g++ -O2 -std=c++17 -DNDEBUG -fno-rtti -ffunction-sections -fdata-sections -w @incArgs -shared -o $tmp @sources `
        -static-libgcc -static-libstdc++ '-Wl,--gc-sections' -s
} elseif ($cl) {
    $objDir = Join-Path $Out 'obj\'
    New-Item -ItemType Directory -Force -Path $objDir | Out-Null
    $incArgs = $includes | ForEach-Object { "/I$_" }
    & cl /nologo /O2 /EHsc /std:c++17 /DNDEBUG /LD /w @incArgs "/Fo$objDir" "/Fe$tmp" @sources /link /OPT:REF
} else {
    throw 'build-luau: neither g++ (MinGW-w64) nor cl (MSVC) is on PATH'
}
if ($LASTEXITCODE -ne 0) { throw "build-luau: compiler failed (exit $LASTEXITCODE)" }

Move-Item -Force $tmp $Dll
Set-Content -LiteralPath $Stamp -Value $stampNow -NoNewline
$size = (Get-Item $Dll).Length
Write-Host "build-luau: $Dll ($size bytes)"
