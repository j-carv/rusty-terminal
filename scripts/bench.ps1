# Acrescenta uma linha datada ao BENCHMARKS.md (tamanho do exe + RAM). Startup, latencia e
# throughput ficam "n/a" ate os milestones que os implementam.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = if ($env:EXE) { $env:EXE } else { "$root\target\release\rterm.exe" }
$ramArgs = if ($env:RAM_ARGS) { $env:RAM_ARGS } else { '--measure-ram 2000' }
$bench = "$root\BENCHMARKS.md"

$size = (Get-Item $exe).Length
$outFile = New-TemporaryFile
try {
    Start-Process -FilePath $exe -ArgumentList $ramArgs -Wait -NoNewWindow -RedirectStandardOutput $outFile | Out-Null
    $text = Get-Content $outFile -Raw
} finally { Remove-Item $outFile -ErrorAction SilentlyContinue }
$ws = 'n/a'; $priv = 'n/a'
if ($text -match 'working_set_kb=(\d+) private_kb=(\d+)') { $ws = $Matches[1]; $priv = $Matches[2] }

$ms = (Select-String -Path "$root\PROGRESS.md" -Pattern '^\*\*Milestone atual:\*\*\s*(M\d+)' | Select-Object -First 1).Matches[0].Groups[1].Value
$commit = (git -C $root rev-parse --short HEAD 2>$null)
if (-not $commit) { $commit = '-' }

if (-not (Test-Path $bench)) {
    @'
# Benchmarks

Historico gerado por `scripts/bench.sh` (Wine) e `scripts/bench.ps1` (Windows nativo).
Numeros sob Wine incluem DLLs do Wine e nao sao iguais aos do Windows real; compare apenas
linhas do mesmo ambiente.

| Data | Milestone | Commit | Ambiente | .exe (bytes) | Working set (KB) | Private (KB) | Startup | Latencia | Throughput |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
'@ | Set-Content $bench
}
$row = "| $(Get-Date -Format yyyy-MM-dd) | $ms | $commit | windows | $size | $ws | $priv | n/a | n/a | n/a |"
Add-Content $bench $row
Write-Host $row
