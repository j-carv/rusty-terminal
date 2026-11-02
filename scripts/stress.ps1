# Testes de estresse do M12 em tamanho cheio (fora do gate: o gate roda a versao pequena dos
# mesmos testes). Equivalente de stress.sh no Windows nativo. Uso:
#   scripts\stress.ps1 [nucleo|janela|bugs|release|tudo]
#
#   nucleo   tests/stress_core.rs em release (o gate roda em debug): linhas de 1 MiB, 1e6 linhas,
#            OSC de 10 MiB, tempestades de resize, vazamentos
#   janela   tests/stress_window.rs com RTERM_STRESS_FULL=1: 50 abas, splits ate caber,
#            inundacoes de 200 MiB, 5000 mensagens de foco / Ctrl+C, 120 reescritas de config, o
#            "macaco" com 100 mil mensagens aleatorias. No Windows real os contadores GDI/USER e de
#            handles sao de verdade (tolerancia de 5 objetos GDI/USER e 10 handles)
#   bugs     os testes #[ignore = "BUG: ..."] (cada um DEVE falhar enquanto o bug existe; o script
#            so mostra o resultado, nao falha por causa deles)
#   release  a inundacao de COPYDATA contra o rterm.exe de release, para os numeros de
#            latencia que o usuario sente (o de debug e varias vezes mais lento)
#   tudo     os quatro, nessa ordem (padrao)
#
# Env: RTERM_TARGET (alvo do cargo; padrao: o do host).
param([string]$What = 'tudo')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
. "$PSScriptRoot\lib.ps1"

$logDir = "$root\target\stress-logs"
New-Item -ItemType Directory -Force -Path $logDir | Out-Null

$env:RUSTFLAGS = '-D warnings'
$env:RUST_BACKTRACE = '0'

$targetArgs = @()
if ($env:RTERM_TARGET) { $targetArgs = @('--target', $env:RTERM_TARGET) }

$failed = @()
# Os numeros medidos (eprintln! dos testes) e o resultado de cada teste.
$keep = '^test |MiB|KiB|pings|resizes|monkey|paste|round|sessions|flood|storm|WM_DPICHANGED|reloads|search during|baseline|terminal heap|history'
function Invoke-Run([string]$Name, [scriptblock]$Body) {
    $log = "$logDir\$Name.log"
    Write-Host "== $Name"
    $ok = Invoke-Logged $log $Body
    Get-Content $log | Where-Object { $_ -match $keep } | ForEach-Object { Write-Host "        $_" }
    if (-not $ok) {
        Write-Host "FAIL  $Name  (log: $log)"
        Get-Content $log | Select-Object -Last 15 | ForEach-Object { Write-Host "        $_" }
        $script:failed += $Name
    } else {
        Write-Host "PASS  $Name"
    }
}

function Invoke-Core {
    Invoke-Run 'stress-core' { cargo test --release --test stress_core -- --nocapture --test-threads=4 }
}

function Invoke-Window {
    $env:RTERM_STRESS_FULL = '1'
    Invoke-Run 'stress-window' { cargo test @targetArgs --test stress_window -- --nocapture --test-threads=1 }
}

function Invoke-Bugs {
    # Cada um falha enquanto o bug existe; o resultado e informativo.
    Write-Host '== bugs conhecidos (devem falhar enquanto existirem)'
    $log = "$logDir\stress-bugs.log"
    [void](Invoke-Logged $log { cargo test @targetArgs --test stress_window -- --ignored --nocapture --test-threads=1 })
    Get-Content $log | Where-Object { $_ -match '^test .*(ok|FAILED)$|test result' } | ForEach-Object { Write-Host "        $_" }
}

function Invoke-ReleaseFlood {
    # Os testes de inundacao contra o executavel de release (precisa de `cargo build --release`).
    $exe = Get-RtermExe $root
    if (-not (Test-Path $exe)) {
        cargo build --release @targetArgs
        if ($LASTEXITCODE -ne 0) { throw 'cargo build --release falhou' }
    }
    $env:RTERM_STRESS_FULL = '1'
    $env:RTERM_STRESS_EXE = $exe
    Invoke-Run 'stress-window-release' { cargo test @targetArgs --test stress_window -- --nocapture --test-threads=1 a_copydata_flood }
    Remove-Item Env:\RTERM_STRESS_EXE -ErrorAction SilentlyContinue
}

switch ($What) {
    'nucleo' { Invoke-Core }
    'janela' { Invoke-Window }
    'bugs' { Invoke-Bugs }
    'release' { Invoke-ReleaseFlood }
    'tudo' { Invoke-Core; Invoke-Window; Invoke-Bugs; Invoke-ReleaseFlood }
    default { Write-Host "uso: stress.ps1 [nucleo|janela|bugs|release|tudo]"; exit 2 }
}

Write-Host ''
if ($failed.Count -eq 0) { Write-Host 'STRESS: PASS'; exit 0 }
Write-Host "STRESS: FAIL ($($failed -join ' '))"
exit 1
