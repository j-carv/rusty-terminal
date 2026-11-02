# Mede o startup do rterm: do inicio do `main` ate o primeiro WM_PAINT que da BitBlt na janela,
# N execucoes, mediana e p95 (PLAN.md: meta < 50 ms). O terminal escreve as marcas em stderr
# quando RTERM_STARTUP_LOG=1 (src/platform/perf.rs). Equivalente de bench-startup.sh (Windows real).
#
# Uso: scripts\bench-startup.ps1 [N]          (N = 15 por padrao)
#   env: EXE, STARTUP_RUNS, BENCH_STARTUP_ARGS (argumentos extras do rterm), BENCH_QUIET=1 (so a linha final,
#        usada por scripts\bench.ps1)
# Saida: uma linha "startup: first_frame median=... p95=..." (us) e a mediana de cada fase.
param([int]$N = 0)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. "$PSScriptRoot\lib.ps1"

# N: argumento, senao STARTUP_RUNS, senao 15 (como o bench.sh repassa).
if ($N -le 0) {
    if ($env:STARTUP_RUNS) { $N = [int]$env:STARTUP_RUNS } else { $N = 15 }
}

$exe = Get-RtermExe $root
if (-not (Test-Path $exe)) { Write-Host "bench-startup: $exe nao existe (rode o build release)"; exit 1 }
$outDir = "$root\target\bench"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$cfg = "$outDir\startup.conf"
Set-Content -Path $cfg -Value "[cursor]`nblink = false" -Encoding Ascii
$extra = $env:BENCH_STARTUP_ARGS

function Invoke-OneRun {
    $a = "--config `"$cfg`" --measure-ram 1200"
    if ($extra) { $a = "$a $extra" }
    $r = Invoke-Rterm $exe $a @{ RTERM_STARTUP_LOG = '1' }
    return @($r.Err -split "`r?`n")
}

# Aquecimento (cache de arquivos).
Invoke-OneRun | Out-Null
$all = @()
for ($i = 0; $i -lt $N; $i++) { $all += Invoke-OneRun }

# Valores numericos do campo (indice a partir de 0 apos split em espacos) das linhas que casam.
function Get-Col([string]$Pattern, [int]$Index) {
    $vals = @()
    foreach ($l in $all) {
        if ($l -match $Pattern) {
            $f = @($l -split '\s+')
            if ($f.Count -gt $Index -and $f[$Index] -match '^\d+$') { $vals += [long]$f[$Index] }
        }
    }
    return Get-Stats $vals
}

# "rterm: startup first-frame <us> us process-age <us> us": campos 3 e 6 (de 0).
$ff = Get-Col '^rterm: startup first-frame ' 3
$age = Get-Col '^rterm: startup first-frame ' 6
$fo = Get-Col '^rterm: startup first-output-frame ' 3
Write-Host "startup: first_frame median=$($ff.Median)us p95=$($ff.P95)us min=$($ff.Min)us (n=$($ff.Count), do main ao 1o WM_PAINT); desde a criacao do processo median=$($age.Median)us p95=$($age.P95)us; 1o paint com saida do shell median=$($fo.Median)us p95=$($fo.P95)us"
if ($env:BENCH_QUIET -ne '1') {
    Write-Host 'fases (mediana, us desde o main; entre parenteses o custo da fase):'
    foreach ($ph in @('config', 'dpi', 'class', 'window', 'renderer', 'setpos', 'dwm', 'spawn', 'pre_state', 'state_built', 'on_size', 'icons', 'state', 'paint_begin', 'paint_rendered')) {
        $m = Get-Col "^rterm: startup mark $ph " 4
        $costs = @()
        foreach ($l in $all) {
            if ($l -match "^rterm: startup mark $ph .*\(\+(\d+)\)") { $costs += [long]$Matches[1] }
        }
        $d = Get-Stats $costs
        Write-Host ('  {0,-9} {1,7} (+{2})' -f $ph, $m.Median, $d.Median)
    }
}
exit 0
