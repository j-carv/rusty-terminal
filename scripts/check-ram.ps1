# Sobe o terminal, espera, le o working set e compara com o limite do milestone.
# Gate: WorkingSetSize (metrica do PLAN.md). PrivateUsage tambem e impresso.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = if ($env:EXE) { $env:EXE } else { "$root\target\release\rterm.exe" }
$ramArgs = if ($env:RAM_ARGS) { $env:RAM_ARGS } else { '--measure-ram 2000' }

# Milestone: variavel MILESTONE ou a linha "**Milestone atual:** Mx" do PROGRESS.md.
$ms = $env:MILESTONE
if (-not $ms) {
    $m = Select-String -Path "$root\PROGRESS.md" -Pattern '^\*\*Milestone atual:\*\*\s*(M\d+)' | Select-Object -First 1
    if ($m) { $ms = $m.Matches[0].Groups[1].Value }
}
$limitLine = Get-Content "$PSScriptRoot\ram-limits.txt" | Where-Object { $_ -match "^$ms\s+(\d+)" } | Select-Object -First 1
if (-not $limitLine) { Write-Host "check-ram: sem limite para '$ms' em scripts/ram-limits.txt"; exit 1 }
$limitKb = [int](($limitLine -split '\s+')[1])
if (-not (Test-Path $exe)) { Write-Host "check-ram: $exe nao existe (rode cargo build --release)"; exit 1 }

# O release usa o subsistema GUI: stdout so e capturado via redirecionamento do Start-Process.
$outFile = New-TemporaryFile
try {
    $p = Start-Process -FilePath $exe -ArgumentList $ramArgs -Wait -PassThru -NoNewWindow -RedirectStandardOutput $outFile
    $text = Get-Content $outFile -Raw
} finally { Remove-Item $outFile -ErrorAction SilentlyContinue }

if ($text -notmatch 'working_set_kb=(\d+) private_kb=(\d+)') { Write-Host "check-ram: saida inesperada: '$text'"; exit 1 }
$ws = [int]$Matches[1]; $priv = [int]$Matches[2]
Write-Host "check-ram: milestone=$ms working_set=${ws}KB private=${priv}KB limite=${limitKb}KB (gate: working_set)"
if ($ws -ge $limitKb) { exit 1 }
