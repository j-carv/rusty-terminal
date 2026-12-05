# Monta o instalador com janela (rusty-setup.exe, crate setup\) com o MSI dentro. Twin de scripts/build-setup.sh
# (ver docs\INSTALL.md, "Instalador com janela").
#
# Uso:  scripts\build-setup.ps1 -Version 0.1.0-alpha.1 [-Msi <arquivo.msi>] [-OutFile <saida.exe>]
#
# Padrao: msi = dist\rusty-<versao>-windows-x64.msi; saida = dist\rusty-<versao>-windows-x64-setup.exe.
# O build.rs do crate le o MSI apontado por RUSTY_SETUP_MSI e o embute. Se dist\SHA256SUMS.txt existe, a linha do
# instalador entra nele (ou e trocada).
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$Msi,
    [Alias('out')][string]$OutFile
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
. "$PSScriptRoot\lib.ps1"

$win = 'x86_64-pc-windows-gnu'
$name = "rusty-$Version-windows-x64"
if (-not $Msi) { $Msi = "$root\dist\$name.msi" }
if (-not $OutFile) { $OutFile = "$root\dist\$name-setup.exe" }
if (-not (Test-Path -LiteralPath $Msi -PathType Leaf)) { throw "build-setup: falta o MSI: $Msi (rode scripts\package-release.ps1 antes)" }
$Msi = (Resolve-Path -LiteralPath $Msi).ProviderPath

$env:RUSTY_SETUP_MSI = $Msi
$env:RUSTY_SETUP_VERSION = $Version
Invoke-CargoRelease -p rusty-setup --target $win
$code = $LASTEXITCODE
Remove-Item Env:\RUSTY_SETUP_MSI
Remove-Item Env:\RUSTY_SETUP_VERSION
if ($code -ne 0) { throw "build-setup: cargo build falhou (codigo $code)" }
$outDir = Split-Path -Parent $OutFile
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
Copy-Item -LiteralPath "$root\target\$win\release\rusty-setup.exe" -Destination $OutFile -Force

$sums = Join-Path $outDir 'SHA256SUMS.txt'
if (Test-Path -LiteralPath $sums -PathType Leaf) {
    $base = Split-Path -Leaf $OutFile
    $lines = @(Get-Content -LiteralPath $sums | Where-Object { $_ -and -not $_.EndsWith("  $base") })
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $OutFile).Hash.ToLowerInvariant()
    $lines += "$hash  $base"
    $utf8 = New-Object -TypeName Text.UTF8Encoding -ArgumentList $false
    [IO.File]::WriteAllText($sums, (($lines -join "`n") + "`n"), $utf8)
}
Write-Host "build-setup: $OutFile ($((Get-Item -LiteralPath $OutFile).Length) bytes)"
