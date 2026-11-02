# Acrescenta uma linha datada ao BENCHMARKS.md: tamanho do exe, RAM, startup, latencia tecla-pixel,
# `type` de 100 MB de ponta a ponta e CPU ociosa (Windows nativo; scripts/bench.sh e o do Wine).
# A coluna Throughput resume a enxurrada; a vazao do nucleo puro (sem janela nem ConPTY) so entra
# com BENCH_THROUGHPUT=1 (cargo test --release --test throughput).
#
# Uso: scripts\bench.ps1      env: EXE, RAM_ARGS, BENCH_LABEL (rotulo do milestone; padrao o do
#   PROGRESS.md), BENCH_QUICK=1 (so tamanho e RAM), BENCH_THROUGHPUT=1, FLOOD_MB (100),
#   STARTUP_RUNS (15)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. "$PSScriptRoot\lib.ps1"

$exe = Get-RtermExe $root
$bench = "$root\BENCHMARKS.md"
$ramArgs = if ($env:RAM_ARGS) { $env:RAM_ARGS } else { '--measure-ram 2000' }
$label = if ($env:BENCH_LABEL) { $env:BENCH_LABEL } else { Get-Milestone $root }

if (-not (Test-Path $exe)) { Write-Host "bench: $exe nao existe (rode o build release)"; exit 1 }
$size = (Get-Item $exe).Length

$run = Invoke-Rterm $exe $ramArgs $null
$out = ($run.Out -split "`r?`n" | Where-Object { $_ -match 'working_set_kb=' } | Select-Object -Last 1)
$ws = Get-Field "$out" 'working_set_kb'
$priv = Get-Field "$out" 'private_kb'
if (-not $ws) { $ws = 'n/a' }
if (-not $priv) { $priv = 'n/a' }
$envName = 'windows'
$commit = (git -C $root rev-parse --short HEAD 2>$null)
if (-not $commit) { $commit = '-' }

# Roda um script .ps1 com variaveis de ambiente extras e devolve a saida inteira (todos os fluxos) como texto.
function Invoke-Sub([string]$Script, [hashtable]$EnvVars) {
    $saved = @{}
    foreach ($k in $EnvVars.Keys) {
        $saved[$k] = [Environment]::GetEnvironmentVariable($k)
        [Environment]::SetEnvironmentVariable($k, [string]$EnvVars[$k])
    }
    $saveEap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $lines = & "$PSScriptRoot\$Script" *>&1 | ForEach-Object { "$_" }
        return ($lines -join "`n")
    } catch {
        return ''
    } finally {
        $ErrorActionPreference = $saveEap
        foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) }
    }
}
function Get-Num([string]$Text, [string]$Name) {
    $m = [regex]::Match($Text, "$Name=([0-9.]+)")
    if ($m.Success) { return $m.Groups[1].Value }
    return ''
}

$startup = 'n/a'
$latency = 'n/a'
$throughput = 'n/a'
if ($env:BENCH_QUICK -ne '1') {
    # Startup: do main ao primeiro WM_PAINT (scripts\bench-startup.ps1).
    $runs = if ($env:STARTUP_RUNS) { $env:STARTUP_RUNS } else { '15' }
    $text = Invoke-Sub 'bench-startup.ps1' @{ BENCH_QUIET = '1'; STARTUP_RUNS = $runs }
    $line = ($text -split "`n" | Where-Object { $_ -match '^startup:' } | Select-Object -First 1)
    $med = Get-Num "$line" 'first_frame median'
    $p95 = Get-Num "$line" 'p95'
    if ($med -and $p95) {
        $startup = 'mediana {0} ms / p95 {1} ms (main ao 1o WM_PAINT)' -f [math]::Floor([long]$med / 1000), [math]::Floor([long]$p95 / 1000)
    }

    # Latencia tecla-pixel (scripts\bench-latency.ps1).
    $text = Invoke-Sub 'bench-latency.ps1' @{}
    $line = ($text -split "`n" | Where-Object { $_ -match '^latency: mediana' } | Select-Object -First 1)
    if ($line) { $latency = ("$line" -replace '^latency: ', '').Trim() }

    # `type` de 100 MB (scripts\bench-flood.ps1) sem digitar, para as pinturas e o tempo; uma segunda
    # passada de 30 MB com teclas via SendInput para a resposta da janela; CPU ociosa
    # (scripts\bench-idle.ps1).
    $mb = if ($env:FLOOD_MB) { $env:FLOOD_MB } else { '100' }
    $flood = Invoke-Sub 'bench-flood.ps1' @{ FLOOD_KEYS = '0'; FLOOD_MB = $mb }
    $typed = Invoke-Sub 'bench-flood.ps1' @{ FLOOD_KEYS = ''; FLOOD_MB = '30' }
    $ping = ''
    $pl = ($typed -split "`n" | Where-Object { $_ -match 'flood: uiping' } | Select-Object -First 1)
    if ($pl) {
        $pm = [regex]::Match("$pl", 'p99_us=(\d+) max_us=(\d+)')
        if ($pm.Success) { $ping = "p99 $($pm.Groups[1].Value) us, max $($pm.Groups[2].Value) us" }
    }
    $peak = Get-Num $flood 'peak_working_set_kb'
    $idleText = Invoke-Sub 'bench-idle.ps1' @{}
    $idle = ($idleText -split "`n" | Where-Object { $_ -match 'run_ms' } | Select-Object -First 1)
    $idle = ("$idle" -replace '^idle: ', '')
    $idle = (($idle -split ' ' | Select-Object -First 4) -join ' ')
    if (-not $idle) { $idle = 'n/a' }
    $throughput = "$mb MB de ponta a ponta: $(Get-Num $flood 'feed_ms') ms no terminal ($(Get-Num $flood 'mb_per_s') MB/s), $(Get-Num $flood 'paints') pinturas, pico $peak KB; digitando durante 30 MB: ping da UI $ping, espera maxima de tecla $(Get-Num $typed 'input_wait_max_ms') ms; ocioso sem foco: $idle"
    if ($env:BENCH_THROUGHPUT -eq '1') {
        Push-Location $root
        try {
            $saveEap = $ErrorActionPreference
            $ErrorActionPreference = 'Continue'
            $core = & cargo test --release --test throughput -- --ignored --nocapture --test-threads=1 2>&1 | ForEach-Object { "$_" } | Where-Object { $_ -match 'MB/s' }
            $ErrorActionPreference = $saveEap
        } finally { Pop-Location }
        $coreText = (@($core) -join ';')
        if ($coreText.Length -gt 300) { $coreText = $coreText.Substring(0, 300) }
        if (-not $coreText) { $coreText = 'n/a' }
        $throughput = "$throughput; nucleo: $coreText"
    }
}

if (-not (Test-Path $bench)) {
    $header = @(
        '# Benchmarks',
        '',
        'Historico gerado por `scripts/bench.sh` (Wine) e `scripts/bench.ps1` (Windows nativo).',
        'Numeros sob Wine incluem DLLs do Wine e nao sao iguais aos do Windows real; compare apenas',
        'linhas do mesmo ambiente.',
        '',
        '| Data | Milestone | Commit | Ambiente | .exe (bytes) | Working set (KB) | Private (KB) | Startup | Latencia | Throughput |',
        '| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |'
    )
    Set-Content -Path $bench -Value $header -Encoding Ascii
}
$row = "| $(Get-Date -Format yyyy-MM-dd) | $label | $commit | $envName | $size | $ws | $priv | $startup | $latency | $throughput |"
Add-Content -Path $bench -Value $row
Write-Host $row
exit 0
