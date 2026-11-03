# Gate de todo commit (Windows nativo). Mesmos passos de verify.sh, na mesma ordem; a conferencia
# estatica entre os dois (scripts/check-ps1-parity.sh) roda no Linux. Windows PowerShell 5.1 e pwsh 7.
#
# Env: RTERM_TARGET (ex.: x86_64-pc-windows-gnu; padrao: o alvo do host, normalmente MSVC),
#      EXE, MILESTONE, RAM_ARGS (repassados a check-ram.ps1 / check-size.ps1).
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
. "$PSScriptRoot\lib.ps1"

# Mesmas flags em todos os passos para reaproveitar o cache do target\.
$env:RUSTFLAGS = '-D warnings'

$global:RtermLogDir = "$root\target\verify-logs"
New-Item -ItemType Directory -Force -Path $global:RtermLogDir | Out-Null
$global:RtermFailed = @()

$targetArgs = @()
if ($env:RTERM_TARGET) { $targetArgs = @('--target', $env:RTERM_TARGET) }

# Python (so para scripts/install-check.py); '' se nao houver um que funcione.
function Find-Python {
    $saved = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        foreach ($c in @('python3', 'python', 'py')) {
            $cmd = Get-Command $c -ErrorAction SilentlyContinue
            if (-not $cmd) { continue }
            & $cmd.Source -I -c 'import sys' 2>$null | Out-Null
            if ($LASTEXITCODE -eq 0) { return $cmd.Source }
        }
    } finally { $ErrorActionPreference = $saved }
    return ''
}

# Alvos que o cargo listou como falhos no log do passo 'test' ("error: N targets failed: -p rterm --lib,
# -p rterm --test golden, ..."): a linha pode vir com os alvos na mesma linha ou nas seguintes, indentadas.
function Get-FailedTargets([string[]]$Lines) {
    $targets = New-Object System.Collections.ArrayList
    for ($i = 0; $i -lt $Lines.Count; $i++) {
        $m = [regex]::Match($Lines[$i], 'targets? failed:\s*(.*)$')
        if (-not $m.Success) { continue }
        $items = @($m.Groups[1].Value)
        for ($j = $i + 1; $j -lt $Lines.Count -and $Lines[$j] -match '^\s+`?-p '; $j++) { $items += $Lines[$j] }
        foreach ($item in $items) {
            foreach ($t in ($item -split ',')) {
                $t = $t.Trim().Trim([char]96).Trim()
                if ($t -match '^-p \S+') { [void]$targets.Add($t) }
            }
        }
        break
    }
    return @($targets | Select-Object -Unique)
}

# So com VERIFY_RERUN_FAILED=1 (CI, job nao bloqueante): roda de novo, uma so vez e com --test-threads=1,
# cada alvo que falhou no passo 'test' e mostra o diagnostico dele (ate 120 linhas por alvo). Nao muda o
# veredito: o passo 'test' continua FAIL.
function Invoke-RerunFailedTargets([string]$TestLog) {
    $lines = @()
    if (Test-Path -LiteralPath $TestLog) { $lines = @(Get-Content -LiteralPath $TestLog) }
    $targets = @(Get-FailedTargets $lines)
    Write-Host "RERUN  $($targets.Count) alvo(s) de teste com falha, --test-threads=1 (uma vez cada)"
    $n = 0
    foreach ($t in $targets) {
        $n++
        $log = Join-Path $global:RtermLogDir ("rerun-$n.log")
        $spec = @($t -split '\s+' | Where-Object { $_ })
        $cargoArgs = @('test') + $spec + $targetArgs + @('--no-fail-fast', '--', '--test-threads=1')
        $ok = Invoke-Logged $log { cargo @cargoArgs }
        if ($ok) { Write-Host "RERUN  PASS  $t" } else { Write-Host "RERUN  FAIL  $t  (log: $log)" }
        $rl = @(Get-Content -LiteralPath $log)
        foreach ($name in @(Get-FailedTestNames $rl | Select-Object -First 50)) { Write-Host "FAILED TEST| [$t] $name" }
        $diag = @(Get-DiagnosticLines $rl 120)
        Write-Host "DIAG| --- $t (maximo 120 linhas)"
        foreach ($d in $diag) { Write-Host "DIAG| [$t] $d" }
    }
}

# src/core nao pode ter `unsafe` nem referencias a Win32/Windows, e mod.rs proibe unsafe.
function Test-CorePurity {
    $hits = @(Get-ChildItem -Path "$root\src\core" -Recurse -File | Select-String -Pattern '\b(unsafe|windows|win32)\b')
    if ($hits.Count -gt 0) {
        $hits | ForEach-Object { Write-Host $_ }
        Write-Host 'src/core contem unsafe ou referencia a Windows/Win32'
        $global:LASTEXITCODE = 1
        return
    }
    if (-not (Select-String -Path "$root\src\core\mod.rs" -Pattern '^#!\[forbid\(unsafe_code\)\]' -Quiet)) {
        Write-Host 'src/core/mod.rs sem #![forbid(unsafe_code)]'
        $global:LASTEXITCODE = 1
    }
}

# (a) build sem warnings (workspace: o terminal e os comandos Unix em utils\)
Invoke-Step 'build-release' { cargo build --release --workspace @targetArgs }
# (b0) motor de mods: target\mods\rusty-luau.dll, carregada pelos testes de mods (tests\mods_host.rs)
Invoke-Step 'build-luau' { & "$PSScriptRoot\build-luau.ps1" }
# (b0') host dos mods: rusty_mods.dll (mods-dll\), na pasta do perfil de teste (debug) para os testes
Invoke-Step 'build-mods' { cargo build -p rusty-mods @targetArgs }
# (b0'') modal de configuracao: rusty_ui.dll (ui-dll\), na pasta do perfil de teste (debug) para tests\modal_*.rs
Invoke-Step 'build-ui' { cargo build -p rusty-ui @targetArgs }
# (b) testes: nucleo + golden + janela (o alvo Windows e o nativo aqui)
Invoke-Step 'test' { cargo test --workspace --no-fail-fast @targetArgs }
if ($env:VERIFY_RERUN_FAILED -eq '1' -and ($global:RtermFailed -contains 'test')) {
    Invoke-RerunFailedTargets (Join-Path $global:RtermLogDir 'test.log')
}
# (c) clippy
Invoke-Step 'clippy' { cargo clippy --workspace --all-targets @targetArgs -- -D warnings }
Invoke-Step 'fmt' { cargo fmt --all --check }
# (d) a (f) politicas do projeto
Invoke-Step 'check-deps' { & "$PSScriptRoot\check-deps.ps1" }
Invoke-Step 'check-ram' { & "$PSScriptRoot\check-ram.ps1" }
Invoke-Step 'check-size' { & "$PSScriptRoot\check-size.ps1" }
# (f2) instaladores: conferencia estatica (precisa de Python; sem ele o passo e pulado com aviso)
Invoke-Step 'install-check' {
    $py = Find-Python
    if (-not $py) { Write-Host 'install-check: SKIP (Python nao encontrado; instale para rodar scripts\install-check.py)' }
    else { & $py -I "$PSScriptRoot\install-check.py" }
}
# (f2') instalador MSI: scripts\msi-check.py com Python (com wixl, se houver, monta e confere o .msi); sem
# Python, a conferencia estatica em PowerShell (scripts\msi-check.ps1). A parte de wixl so roda no gate Linux.
Invoke-Step 'msi-check' {
    $py = Find-Python
    if (-not $py) {
        Write-Host 'msi-check: Python nao encontrado; conferencia estatica em PowerShell (msi-check.ps1)'
        & "$PSScriptRoot\msi-check.ps1"
    }
    else { & $py -I "$PSScriptRoot\msi-check.py" }
}
# (f3) motor de mods em Luau: rusty-luau.dll (cache) e o teste dela carregada, como o rterm.exe faria
Invoke-Step 'luau-engine' { & "$PSScriptRoot\test-luau-engine.ps1" }
# (g) pureza do nucleo
Invoke-Step 'check-core-purity' { Test-CorePurity }

# AVISO de RAM (check-ram sai com 0 quando so ha aviso): repetido no fim, sem mudar o veredito.
$ramLog = "$global:RtermLogDir\check-ram.log"
if (Test-Path -LiteralPath $ramLog) {
    Get-Content -LiteralPath $ramLog | Where-Object { $_ -match ' -> AVISO$' } | ForEach-Object { Write-Host "AVISO| $_" }
}

Write-Host ''
if ($global:RtermFailed.Count -eq 0) { Write-Host 'VERIFY: PASS'; exit 0 }
Write-Host "VERIFY: FAIL ($($global:RtermFailed -join ' '))"
exit 1
