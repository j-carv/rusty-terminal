# `type` de um arquivo grande (100 MB por padrao) de ponta a ponta: filho -> ConPTY -> thread de
# leitura -> canal -> UI -> parser -> pintura. Mede (a) o tempo total e (b) se a janela continua
# viva durante a enxurrada: um ping de mensagem a cada 5 ms e uma tecla (SendInput) a cada rodada,
# com o maior atraso, e os contadores do proprio terminal (RTERM_PERF_LOG=1: maior fatia de
# WM_PTY, pinturas, maior intervalo entre pinturas, pico de working set).
# Equivalente de bench-flood.sh (Windows real).
#
# Uso: scripts\bench-flood.ps1            (FLOOD_MB=100, FLOOD_BLOCK=65536)
#   env: EXE, FLOOD_KEYS ('0' = sem digitar durante a enxurrada; o Windows nao guarda variavel de
#        ambiente vazia, entao o '' do .sh vira '0' aqui; padrao: digita), FLOOD_MB, FLOOD_BLOCK
#        (bytes por WriteFile do filho), FLOOD_HOLD (s que o filho espera no fim, 3), FLOOD_CAP
#        (s, teto da execucao, 600)
# Saida: linhas "flood: ..." e, no fim, um resumo.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. "$PSScriptRoot\lib.ps1"

$exe = Get-RtermExe $root
$mb = if ($env:FLOOD_MB) { [int]$env:FLOOD_MB } else { 100 }
$block = if ($env:FLOOD_BLOCK) { [int]$env:FLOOD_BLOCK } else { 65536 }
$hold = if ($env:FLOOD_HOLD) { [int]$env:FLOOD_HOLD } else { 3 }
$cap = if ($env:FLOOD_CAP) { [int]$env:FLOOD_CAP } else { 600 }
$keys = ($env:FLOOD_KEYS -ne '0')
$demo = "$root\scripts\demo"
$outDir = "$root\target\bench"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
if (-not (Test-Path $exe)) { Write-Host "bench-flood: $exe nao existe (rode o build release)"; exit 1 }

# O arquivo: linhas ASCII de ~100 colunas com CRLF, o que `type` de um log imprime.
$file = "$outDir\flood-$mb.txt"
$want = [long]$mb * 1024 * 1024
$have = 0
if (Test-Path $file) { $have = (Get-Item $file).Length }
if ($have -ne $want) {
    $sb = New-Object System.Text.StringBuilder
    for ($i = 0; $i -lt 10000; $i++) {
        [void]$sb.Append(('line {0:D7} lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor 0123456789' -f $i))
        [void]$sb.Append("`r`n")
    }
    $bytes = [System.Text.Encoding]::ASCII.GetBytes($sb.ToString())
    $fs = [System.IO.File]::Create($file)
    try {
        while ($fs.Length -lt $want) { $fs.Write($bytes, 0, $bytes.Length) }
        $fs.SetLength($want)
    } finally { $fs.Dispose() }
}

foreach ($tool in @('flood', 'uiping')) {
    & rustc --edition 2021 -C opt-level=2 -C panic=abort "$demo\$tool.rs" -o "$outDir\$tool.exe"
    if ($LASTEXITCODE -ne 0) { Write-Host "bench-flood: nao foi possivel compilar $tool.rs"; exit 1 }
}

$cfg = "$outDir\flood.conf"
Set-Content -Path $cfg -Value "[cursor]`nblink = false" -Encoding Ascii
$marker = "$outDir\flood.done"
Remove-Item $marker, "$outDir\flood.err", "$outDir\uiping.out" -ErrorAction SilentlyContinue

# --cmd recebe a linha de comando do filho entre aspas; as aspas internas vao escapadas (\").
$child = "\`"$outDir\flood.exe\`" \`"$file\`" $block $hold \`"$marker\`""
$errFile = "$outDir\flood.err"
$stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
$savedPerf = $env:RTERM_PERF_LOG
$savedInput = $env:RTERM_INPUT_LOG
$env:RTERM_PERF_LOG = '1'
$env:RTERM_INPUT_LOG = '1'
try {
    $app = Start-Process -FilePath $exe -ArgumentList "--config `"$cfg`" --cmd `"$child`"" `
        -PassThru -NoNewWindow -RedirectStandardOutput "$outDir\flood.out" -RedirectStandardError $errFile
} finally {
    $env:RTERM_PERF_LOG = $savedPerf
    $env:RTERM_INPUT_LOG = $savedInput
}
$pingArgs = "20000 $cap 5"
if ($keys) { $pingArgs = "$pingArgs keys" }
$ping = Start-Process -FilePath "$outDir\uiping.exe" -ArgumentList $pingArgs -PassThru -NoNewWindow `
    -RedirectStandardOutput "$outDir\uiping.out"
if (-not $app.WaitForExit($cap * 1000)) { $app.Kill() }
$stopwatch.Stop()
if (-not $ping.WaitForExit(30000)) { $ping.Kill() }

$err = (Get-Content $errFile -Raw)
if ($null -eq $err) { $err = '' }
$lines = @($err -split "`r?`n")
function Get-Num([string]$Name) {
    $m = [regex]::Match($err, "$Name=([0-9.]+)")
    if ($m.Success) { return $m.Groups[1].Value }
    return ''
}
$childMs = 'n/a'
if (Test-Path $marker) { $childMs = (Get-Content $marker -Raw).Trim() }
$keysSent = @($lines | Where-Object { $_ -match 'rterm: input 78' }).Count
$total = '{0:N1}' -f $stopwatch.Elapsed.TotalSeconds
Write-Host "flood: $mb MB, total $total s wall (inclui $hold s de espera do filho); filho escreveu em $childMs ms; terminal: feed_ms=$(Get-Num feed_ms) mb_per_s=$(Get-Num mb_per_s) bytes=$(Get-Num bytes)"
Write-Host "flood: UI: pty_max_us=$(Get-Num pty_max_us) pty_msgs=$(Get-Num pty_msgs) paints=$(Get-Num paints) paint_max_us=$(Get-Num paint_max_us) gap_max_us=$(Get-Num gap_max_us) input_wait_max_ms=$(Get-Num input_wait_max_ms) keys_handled=$keysSent"
$pingOut = ''
if (Test-Path "$outDir\uiping.out") { $pingOut = (Get-Content "$outDir\uiping.out" -Raw) }
Write-Host ("flood: " + "$pingOut".Trim())
$mem = $lines | Where-Object { $_ -match 'perf working_set_kb' } | Select-Object -First 1
Write-Host ("flood: memoria: " + ("$mem" -replace '^rterm: perf ', ''))
$cpu = $lines | Where-Object { $_ -match 'perf run_ms' } | Select-Object -First 1
$cpuWords = @(("$cpu" -replace '^rterm: perf ', '') -split ' ' | Select-Object -First 3)
Write-Host ("flood: cpu: " + ($cpuWords -join ' '))
exit 0
