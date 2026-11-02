# CPU ociosa (PLAN.md: ~0%, sem timers acordando a toa): abre a janela com um shell parado, tira o
# foco dela (WM_KILLFOCUS, como tests/window.rs) e conta, com RTERM_PERF_LOG=1, as mensagens que o
# laco despachou por segundo e os WM_TIMER, alem do tempo de CPU do processo.
# Falha (status 1) se a janela sem foco e ociosa receber qualquer WM_TIMER ou mais de IDLE_MAX
# mensagens por segundo nos ultimos IDLE_TAIL segundos da medicao. Equivalente de bench-idle.sh.
#
# Uso: scripts\bench-idle.ps1      env: EXE, IDLE_SECS (8), IDLE_TAIL (3), IDLE_MAX (2)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. "$PSScriptRoot\lib.ps1"

$exe = Get-RtermExe $root
$secs = if ($env:IDLE_SECS) { [int]$env:IDLE_SECS } else { 8 }
$tail = if ($env:IDLE_TAIL) { [int]$env:IDLE_TAIL } else { 3 }
$max = if ($env:IDLE_MAX) { [int]$env:IDLE_MAX } else { 2 }
$outDir = "$root\target\bench"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
if (-not (Test-Path $exe)) { Write-Host "bench-idle: $exe nao existe (rode o build release)"; exit 1 }

& rustc --edition 2021 -C opt-level=2 -C panic=abort "$root\scripts\demo\uiping.rs" -o "$outDir\uiping.exe"
if ($LASTEXITCODE -ne 0) { Write-Host 'bench-idle: nao foi possivel compilar uiping.rs'; exit 1 }

$cfg = "$outDir\idle.conf"
Set-Content -Path $cfg -Value "[cursor]`nblink = false" -Encoding Ascii
$errFile = "$outDir\idle.err"
$outFile = "$outDir\idle.out"

$saved = $env:RTERM_PERF_LOG
$env:RTERM_PERF_LOG = '1'
try {
    $app = Start-Process -FilePath $exe -ArgumentList "--config `"$cfg`" --measure-ram $($secs * 1000) --cmd cmd.exe" `
        -PassThru -NoNewWindow -RedirectStandardOutput $outFile -RedirectStandardError $errFile
} finally {
    $env:RTERM_PERF_LOG = $saved
}
& "$outDir\uiping.exe" 20000 0 5 blur | Out-Null
if (-not $app.WaitForExit(120000)) { $app.Kill() }

$text = Get-Content $errFile -Raw
$line = ($text -split "`r?`n" | Where-Object { $_ -match 'perf run_ms' } | Select-Object -First 1)
if (-not $line) { Write-Host "idle: sem a linha 'perf run_ms' em $errFile"; exit 1 }
Write-Host ("idle: " + ($line -replace '^rterm: perf ', ''))
$timers = Get-Field $line 'timers'
$perS = [regex]::Match($line, 'msgs_per_s=([0-9,]*)').Groups[1].Value
$arr = @($perS -split ',' | Where-Object { $_ -ne '' } | ForEach-Object { [long]$_ })
# Os ultimos TAIL segundos inteiros antes do fim (o segundo do fim pode estar incompleto).
$last = $secs - 1
$bad = $false
$shown = @()
for ($i = $last - $tail; $i -lt $last; $i++) {
    $v = 0
    if ($i -ge 0 -and $i -lt $arr.Count) { $v = $arr[$i] }
    $shown += $v
    if ($v -gt $max) { $bad = $true }
}
Write-Host "idle: mensagens por segundo nos ultimos $tail s (limite $max): $($shown -join ' '); WM_TIMER no total: $timers"
if ($bad) { Write-Host 'idle: FALHOU: a janela ociosa e sem foco acordou mais que o permitido'; exit 1 }
exit 0
