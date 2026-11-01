# Gate de todo commit (Windows nativo). Mesmos passos de verify.sh, na ordem do PLAN.md.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$env:RUSTFLAGS = '-D warnings'

$failed = @()
function Invoke-Step([string]$Name, [scriptblock]$Body) {
    $global:LASTEXITCODE = 0
    try { & $Body } catch { Write-Host $_; $global:LASTEXITCODE = 1 }
    if ($LASTEXITCODE -eq 0) { Write-Host "PASS  $Name" }
    else { Write-Host "FAIL  $Name"; $script:failed += $Name }
}

Invoke-Step 'build-release' { cargo build --release }
Invoke-Step 'test' { cargo test }
Invoke-Step 'clippy' { cargo clippy --all-targets -- -D warnings }
Invoke-Step 'fmt' { cargo fmt --check }
Invoke-Step 'check-deps' { & "$PSScriptRoot\check-deps.ps1" }
Invoke-Step 'check-ram' { & "$PSScriptRoot\check-ram.ps1" }
Invoke-Step 'check-size' {
    $size = (Get-Item "$root\target\release\rterm.exe").Length
    Write-Host "check-size: $size bytes (limite < 1048576)"
    if ($size -ge 1048576) { $global:LASTEXITCODE = 1 }
}
Invoke-Step 'check-core-purity' {
    $hits = Select-String -Path "$root\src\core\*.rs", "$root\src\core\vt\*.rs" -Pattern '\b(unsafe|windows|win32)\b' -CaseSensitive:$false
    if ($hits) { $hits | ForEach-Object { Write-Host $_ }; $global:LASTEXITCODE = 1 }
}

Write-Host ''
if ($failed.Count -eq 0) { Write-Host 'VERIFY: PASS'; exit 0 }
Write-Host "VERIFY: FAIL ($($failed -join ' '))"
exit 1
