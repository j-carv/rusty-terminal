# Latencia tecla-pixel (RTERM_LATENCY_LOG=1): roda o rterm com keyecho.exe dentro, dirige a janela
# real com keyinject.exe (SendInput, scripts\demo\keys.txt) e resume as linhas "latency
# key-to-pixel N us" do stderr do terminal. Equivalente da parte de latencia de bench.sh /
# scripts/demo/keyecho.sh, para o Windows real.
#
# A janela do rterm precisa ser a janela em primeiro plano durante a medicao (nao mexa no teclado
# nem no mouse por ~1 minuto). Env: EXE, KEYECHO_CASE_TIMEOUT (s, padrao 5).
# Saida: uma linha "latency: mediana X ms / p95 Y ms tecla-pixel (N amostras)" (ou "latency: n/a").
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. "$PSScriptRoot\lib.ps1"

$exe = Get-RtermExe $root
$demo = "$root\scripts\demo"
$outDir = "$root\target\demo"
$timeout = if ($env:KEYECHO_CASE_TIMEOUT) { $env:KEYECHO_CASE_TIMEOUT } else { '5' }
if (-not (Test-Path $exe)) { Write-Host "bench-latency: $exe nao existe (rode o build release)"; exit 1 }
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

foreach ($tool in @('keyecho', 'keyinject')) {
    & rustc --edition 2021 -C opt-level=z -C panic=abort "$demo\$tool.rs" -o "$outDir\$tool.exe"
    if ($LASTEXITCODE -ne 0) { Write-Host "bench-latency: nao foi possivel compilar $tool.rs"; exit 1 }
}

$report = "$outDir\keyecho-report.txt"
$result = "$outDir\lat.result"
$rtermErr = "$outDir\keyecho-rterm.err"
Set-Content -Path $report -Value '' -Encoding Ascii
Set-Content -Path $result -Value '' -Encoding Ascii
Remove-Item "$result.done", "$result.go" -ErrorAction SilentlyContinue
$cfg = "$outDir\plain.conf"
Set-Content -Path $cfg -Value "[cursor]`nblink = false" -Encoding Ascii

$child = "\`"$outDir\keyecho.exe\`" \`"$report\`" 300"
$saved = @{}
foreach ($kv in @{ RTERM_INPUT_LOG = '1'; RTERM_LATENCY_LOG = '1'; RTERM_KEYECHO_EVENTS = '0' }.GetEnumerator()) {
    $saved[$kv.Key] = [Environment]::GetEnvironmentVariable($kv.Key)
    [Environment]::SetEnvironmentVariable($kv.Key, $kv.Value)
}
try {
    $app = Start-Process -FilePath $exe -ArgumentList "--config `"$cfg`" --cmd `"$child`"" -PassThru -NoNewWindow `
        -RedirectStandardOutput "$outDir\keyecho-rterm.out" -RedirectStandardError $rtermErr
} finally {
    foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) }
}
Start-Sleep -Seconds 2
$inj = Start-Process -FilePath "$outDir\keyinject.exe" `
    -ArgumentList "`"$demo\keys.txt`" `"$report`" `"$rtermErr`" `"$result`" $timeout" `
    -PassThru -NoNewWindow -RedirectStandardError "$outDir\keyinject.err"

# Num `@shot` do arquivo de casos o injetor escreve <result>.done e espera <result>.go.
$deadline = (Get-Date).AddMinutes(10)
while (-not $inj.HasExited -and (Get-Date) -lt $deadline) {
    if ((Test-Path "$result.done") -and -not (Test-Path "$result.go")) {
        Set-Content -Path "$result.go" -Value '' -Encoding Ascii
    }
    Start-Sleep -Milliseconds 500
}
if (-not $inj.HasExited) { $inj.Kill() }
if (-not $app.WaitForExit(5000)) { $app.Kill() }

$us = @()
foreach ($l in (Get-Content $rtermErr)) {
    $m = [regex]::Match($l, 'latency key-to-pixel (\d+) us')
    if ($m.Success) { $us += [long]$m.Groups[1].Value }
}
if ($us.Count -eq 0) { Write-Host 'latency: n/a'; exit 0 }
$v = @($us | Sort-Object)
$n = $v.Count
# Mesmos indices do awk de bench.sh: mediana v[int((n+1)/2)], p95 v[int(n*0.95+0.5)] (base 1).
$med = $v[[int][math]::Floor(($n + 1) / 2) - 1]
$i95 = [int][math]::Floor($n * 0.95 + 0.5)
if ($i95 -lt 1) { $i95 = 1 }
if ($i95 -gt $n) { $i95 = $n }
$p95 = $v[$i95 - 1]
$line = 'mediana {0:N1} ms / p95 {1:N1} ms tecla-pixel ({2} amostras)' -f ($med / 1000), ($p95 / 1000), $n
Write-Host "latency: $line"
exit 0
