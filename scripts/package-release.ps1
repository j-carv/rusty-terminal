# Monta os artefatos de uma versao no Windows: o mesmo resultado de scripts/package-release.sh (mesmo
# layout, mesmos nomes, mesmo SHA256SUMS.txt). Usado pelo .github/workflows/release.yml (windows-latest).
#
# Uso:  scripts\package-release.ps1 -Version 0.1.0-alpha.1 [-SkipBuild] [-AllowDirty] [-SkipMsi]
#
# Saidas em dist\: rusty-<versao>-windows-x64.zip, rusty-<versao>-windows-x64.msi (scripts\build-msi.ps1, WiX 3),
# rterm.exe (copia avulsa) e SHA256SUMS.txt. Com -SkipMsi o MSI nao e montado e nao entra no SHA256SUMS.txt: o
# release.yml monta o MSI num passo proprio (continue-on-error) e acrescenta o hash depois.
# Requisitos: cargo com o alvo x86_64-pc-windows-gnu; um g++ (MinGW-w64) no PATH, que e o que
# scripts\build-luau.ps1 usa; git. O alvo e o MinGW de proposito: e o mesmo toolchain do build
# validado sob Wine (ver docs\RELEASING.md). O alvo MSVC fica para a validacao em W-3.9.
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [switch]$SkipBuild,
    [switch]$AllowDirty,
    [switch]$SkipMsi
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
. "$PSScriptRoot\lib.ps1"

$Win = 'x86_64-pc-windows-gnu'
$env:RTERM_TARGET = $Win
$Name = "rusty-$Version-windows-x64"
$Stage = "$root\target\release-stage"
$Pkg = "$Stage\$Name"
$Dist = "$root\dist"
$ExeLimit = 1048576
$rel = Get-ReleaseDir $root

function Fail([string]$Message) {
    throw "package-release: $Message"
}

function Write-LfFile([string]$Path, [string[]]$Lines) {
    $text = ($Lines -join "`n") + "`n"
    $utf8 = New-Object -TypeName Text.UTF8Encoding -ArgumentList $false
    [IO.File]::WriteAllText($Path, $text, $utf8)
}

if ($Version -notmatch '^(\d+\.\d+\.\d+)(-(alpha|beta|rc)\.\d+)?$') {
    Fail "versao invalida: $Version (formato X.Y.Z ou X.Y.Z-alpha.N / -beta.N / -rc.N)"
}
$base = $Matches[1]

# A versao do Cargo tem de ser a base da versao publicada (alpha, beta e rc vao so para a tag).
foreach ($manifest in @('Cargo.toml', 'prompt\Cargo.toml', 'utils\Cargo.toml')) {
    $hit = Select-String -Path "$root\$manifest" -Pattern '^version = "(.*)"' | Select-Object -First 1
    $v = $hit.Matches[0].Groups[1].Value
    if ($v -ne $base) { Fail "$manifest tem version = '$v', esperado '$base'" }
}

$status = git status --porcelain --untracked-files=no
Assert-Native 'git status'
if ($status -and -not $AllowDirty) {
    Fail 'ha alteracoes nao commitadas (-AllowDirty para ignorar em teste)'
}
if ($env:SOURCE_DATE_EPOCH) {
    $sde = [long]$env:SOURCE_DATE_EPOCH
} else {
    $sde = [long](git log -1 --format=%ct)
    Assert-Native 'git log'
}
$commit = (git rev-parse --short=12 HEAD).Trim()
Assert-Native 'git rev-parse'
$when = [DateTimeOffset]::FromUnixTimeSeconds($sde).UtcDateTime

if (-not $SkipBuild) {
    # Mesmas flags do verify.ps1 (o cache do target\ e o mesmo).
    $env:RUSTFLAGS = '-D warnings'
    Write-Host "package-release: build release ($Win)"
    cargo build --release --workspace --target $Win
    Assert-Native 'cargo build'
    & "$PSScriptRoot\build-luau.ps1"
}

foreach ($exe in @('rterm.exe', 'rusty-config.exe', 'rusty-prompt.exe', 'rusty-utils.exe')) {
    if (-not (Test-Path -LiteralPath "$rel\$exe" -PathType Leaf)) { Fail "falta $rel\$exe (rode sem -SkipBuild)" }
}
if (-not (Test-Path -LiteralPath "$root\target\mods\rusty-luau.dll" -PathType Leaf)) {
    Fail 'falta target\mods\rusty-luau.dll (scripts\build-luau.ps1)'
}
if (-not (Test-Path -LiteralPath "$rel\rusty_mods.dll" -PathType Leaf)) {
    Fail "falta $rel\rusty_mods.dll (cargo build --release --workspace)"
}
if (-not (Test-Path -LiteralPath "$rel\rusty_ui.dll" -PathType Leaf)) {
    Fail "falta $rel\rusty_ui.dll (cargo build --release --workspace)"
}
& "$PSScriptRoot\check-size.ps1"
if ($LASTEXITCODE -ne 0) { Fail 'tamanho acima do limite (check-size.ps1)' }

# ---- staging: mesmo layout do repositorio, para que scripts\install.ps1 ache os arquivos.
Remove-Item -Recurse -Force -LiteralPath $Stage -ErrorAction SilentlyContinue
foreach ($d in @('scripts', 'shell', 'utils\shell', 'docs')) {
    New-Item -ItemType Directory -Force -Path "$Pkg\$d" | Out-Null
}
$files = @(
    @("$rel\rterm.exe", 'rterm.exe'),
    @("$rel\rusty-config.exe", 'rusty-config.exe'),
    @("$rel\rusty-prompt.exe", 'rusty-prompt.exe'),
    @("$rel\rusty-utils.exe", 'rusty-utils.exe'),
    @("$root\target\mods\rusty-luau.dll", 'rusty-luau.dll'),
    @("$rel\rusty_mods.dll", 'rusty_mods.dll'),
    @("$rel\rusty_ui.dll", 'rusty_ui.dll'),
    @("$root\README.md", 'README.md'),
    @("$root\README.en.md", 'README.en.md'),
    @("$root\config.example.ini", 'config.example.ini'),
    @("$root\scripts\install.ps1", 'scripts\install.ps1'),
    @("$root\scripts\uninstall.ps1", 'scripts\uninstall.ps1'),
    @("$root\shell\rusty-init.ps1", 'shell\rusty-init.ps1'),
    @("$root\utils\shell\rusty-unix.ps1", 'utils\shell\rusty-unix.ps1'),
    @("$root\docs\INSTALL.md", 'docs\INSTALL.md'),
    @("$root\docs\WINDOWS-CHECKLIST.md", 'docs\WINDOWS-CHECKLIST.md'),
    @("$root\docs\MODS.md", 'docs\MODS.md'),
    @("$root\docs\MODDING.md", 'docs\MODDING.md'),
    @("$root\docs\MODDING.en.md", 'docs\MODDING.en.md')
)
foreach ($pair in $files) {
    if (-not (Test-Path -LiteralPath $pair[0] -PathType Leaf)) { Fail "falta $($pair[0])" }
    Copy-Item -LiteralPath $pair[0] -Destination "$Pkg\$($pair[1])"
}
Copy-Item -LiteralPath "$root\docs\mods-examples" -Destination "$Pkg\docs\mods-examples" -Recurse
Copy-Item -LiteralPath "$root\docs\mods-template" -Destination "$Pkg\docs\mods-template" -Recurse
if (Test-Path -LiteralPath "$root\LICENSE" -PathType Leaf) {
    Copy-Item -LiteralPath "$root\LICENSE" -Destination "$Pkg\LICENSE"
} else {
    Write-Host 'package-release: AVISO: sem LICENSE no repositorio; o pacote sai sem licenca (ver README, Licenca)'
}

$date = $when.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'", [Globalization.CultureInfo]::InvariantCulture)
$info = @("Rusty $Version", "commit: $commit", "data: $date", "alvo: $Win (MinGW-w64)")
if ($Version.Contains('-')) {
    $info += 'status: pre-release. Validado sob Wine 9; validacao em Windows real pendente (docs/WINDOWS-CHECKLIST.md).'
}
Write-LfFile "$Pkg\VERSION.txt" $info

# Datas fixas e lista em ordem ordinal: mesma entrada, mesmo zip.
Get-ChildItem -LiteralPath $Pkg -Recurse -Force | ForEach-Object { $_.LastWriteTimeUtc = $when }
$names = [string[]]@(Get-ChildItem -LiteralPath $Pkg -Recurse -File | ForEach-Object {
        $_.FullName.Substring($Stage.Length + 1).Replace('\', '/')
    })
# Ordenacao in-place do proprio array (um cast depois de atribuido criaria copia).
[Array]::Sort($names, [StringComparer]::Ordinal)

# ---- zip (System.IO.Compression, sem entradas de diretorio).
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zipTmp = "$Stage\$Name.zip"
Remove-Item -Force -LiteralPath $zipTmp -ErrorAction SilentlyContinue
$zip = [IO.Compression.ZipFile]::Open($zipTmp, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($entryName in $names) {
        $source = Join-Path $Stage ($entryName.Replace('/', '\'))
        $item = $zip.CreateEntry($entryName, [IO.Compression.CompressionLevel]::Optimal)
        $item.LastWriteTime = [DateTimeOffset]$when
        $reader = [IO.File]::OpenRead($source)
        try {
            $writer = $item.Open()
            try { $reader.CopyTo($writer) } finally { $writer.Dispose() }
        } finally { $reader.Dispose() }
    }
} finally {
    $zip.Dispose()
}

# ---- dist\: so os artefatos desta versao.
Remove-Item -Recurse -Force -LiteralPath $Dist -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Dist | Out-Null
Copy-Item -LiteralPath $zipTmp -Destination "$Dist\$Name.zip"
Copy-Item -LiteralPath "$rel\rterm.exe" -Destination "$Dist\rterm.exe"
$sumFiles = @("$Name.zip")
if (-not $SkipMsi) {
    # O MSI sai da mesma pasta de pacote que o zip (WiX 3: scripts\build-msi.ps1).
    & "$PSScriptRoot\build-msi.ps1" -Version $Version -StageDir $Pkg -OutFile "$Dist\$Name.msi"
    if ($LASTEXITCODE -ne 0) { Fail "MSI falhou (scripts\build-msi.ps1, codigo $LASTEXITCODE)" }
    $sumFiles += "$Name.msi"
}
$sumFiles += 'rterm.exe'
$sums = @()
foreach ($f in $sumFiles) {
    $h = (Get-FileHash -Algorithm SHA256 -LiteralPath "$Dist\$f").Hash.ToLowerInvariant()
    $sums += "$h  $f"
}
Write-LfFile "$Dist\SHA256SUMS.txt" $sums

# ---- conferencia do zip: entradas obrigatorias, pasta unica e rterm.exe igual ao avulso.
$required = @(
    'rterm.exe', 'rusty-config.exe', 'rusty-prompt.exe', 'rusty-utils.exe', 'rusty-luau.dll', 'rusty_mods.dll', 'rusty_ui.dll',
    'README.md', 'README.en.md', 'config.example.ini', 'VERSION.txt',
    'scripts/install.ps1', 'scripts/uninstall.ps1', 'shell/rusty-init.ps1', 'utils/shell/rusty-unix.ps1',
    'docs/INSTALL.md', 'docs/WINDOWS-CHECKLIST.md', 'docs/MODS.md', 'docs/MODDING.md', 'docs/mods-template/hello/mod.ini'
)
$zip = [IO.Compression.ZipFile]::OpenRead("$Dist\$Name.zip")
try {
    $have = @($zip.Entries | ForEach-Object { $_.FullName })
    foreach ($r in $required) {
        if ($have -notcontains "$Name/$r") { Fail "faltam no zip: $r" }
    }
    if (-not ($have | Where-Object { $_.StartsWith("$Name/docs/mods-examples/") })) { Fail 'docs/mods-examples ausente no zip' }
    foreach ($e in $have) {
        if ($e.EndsWith('/') -or -not $e.StartsWith("$Name/")) { Fail "entrada fora da pasta do pacote: $e" }
    }
    $entry = $zip.GetEntry("$Name/rterm.exe")
    $ms = New-Object IO.MemoryStream
    $s = $entry.Open()
    try { $s.CopyTo($ms) } finally { $s.Dispose() }
    $inside = ([BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($ms.ToArray()))).Replace('-', '').ToLowerInvariant()
    $outside = (Get-FileHash -Algorithm SHA256 -LiteralPath "$Dist\rterm.exe").Hash.ToLowerInvariant()
    if ($inside -ne $outside) { Fail 'rterm.exe do zip difere do avulso' }
    Write-Host "package-release: zip ok ($($have.Count) entradas)"
} finally {
    $zip.Dispose()
}

$zipSize = (Get-Item -LiteralPath "$Dist\$Name.zip").Length
$exeSize = (Get-Item -LiteralPath "$Dist\rterm.exe").Length
Write-Host "package-release: $Dist\$Name.zip ($zipSize bytes)"
if (-not $SkipMsi) {
    $msiSize = (Get-Item -LiteralPath "$Dist\$Name.msi").Length
    Write-Host "package-release: $Dist\$Name.msi ($msiSize bytes)"
}
Write-Host "package-release: $Dist\rterm.exe ($exeSize bytes, limite < $ExeLimit)"
Write-Host 'package-release: SHA256SUMS.txt:'
Get-Content -LiteralPath "$Dist\SHA256SUMS.txt" | ForEach-Object { Write-Host "        $_" }
exit 0
