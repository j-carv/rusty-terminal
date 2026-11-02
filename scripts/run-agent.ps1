# Loop de sessoes curtas do agente (PLAN.md). Crie um arquivo STOP na raiz para parar ao fim da sessao.
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
while ($true) {
    if (Test-Path STOP) { break }
    claude -p (Get-Content prompts/session.md -Raw) --dangerously-skip-permissions
    if ($LASTEXITCODE -ne 0) { Start-Sleep -Seconds 300 }  # limite de uso / erro: espera
    git push origin HEAD 2>$null
    if ($LASTEXITCODE -ne 0) { Write-Host 'run-agent: git push falhou (segue o laco)' }
    Start-Sleep -Seconds 10
}
