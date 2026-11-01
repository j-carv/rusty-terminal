# Falha se Cargo.toml tiver dependencia fora da tabela aprovada de DEPS.md.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

# Crates aprovados: primeira coluna da tabela de DEPS.md (pula cabecalho e separador).
$rows = Get-Content "$root\DEPS.md" | Where-Object { $_ -match '^\|' }
$approved = @($rows | Select-Object -Skip 2 | ForEach-Object { ($_ -split '\|')[1].Trim(' ', '`') } | Where-Object { $_ })

$found = @()
$inSection = $false
foreach ($line in Get-Content "$root\Cargo.toml") {
    if ($line -match '^\s*\[(.+)\]\s*$') {
        $section = $Matches[1].Replace(' ', '')
        $inSection = $section -match '(^|\.)(dev-|build-)?dependencies$'
        if ($section -match '(^|\.)(dev-|build-)?dependencies\.(.+)$') { $found += $Matches[3] }
    }
    elseif ($inSection -and $line -match '^\s*([A-Za-z0-9_-]+)\s*=') { $found += $Matches[1] }
}

$bad = @($found | Where-Object { $approved -notcontains $_ })
foreach ($dep in $bad) { Write-Host "check-deps: dependencia nao aprovada em DEPS.md: $dep" }
if ($bad.Count -gt 0) { exit 1 }
Write-Host "check-deps: ok ($($found.Count) dependencias, todas aprovadas)"
