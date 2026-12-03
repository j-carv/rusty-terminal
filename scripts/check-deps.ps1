# Falha se algum Cargo.toml do workspace (raiz e utils\) tiver dependencia que nao esteja na
# tabela aprovada de DEPS.md. Mesma regra de check-deps.sh.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

# Crates aprovados: primeira coluna das linhas de tabela de DEPS.md (pula cabecalho e separador).
$rows = @(Get-Content "$root\DEPS.md" | Where-Object { $_ -match '^\|' })
$approved = @($rows | Select-Object -Skip 2 | ForEach-Object { ($_ -split '\|')[1].Trim(' ', '`') } | Where-Object { $_ })

# Entradas de dependencia em cada Cargo.toml do workspace: chaves dentro de [*dependencies] e
# tabelas no formato [dependencies.nome].
$found = @()
foreach ($manifest in @("$root\Cargo.toml", "$root\utils\Cargo.toml", "$root\mods-dll\Cargo.toml", "$root\ui-dll\Cargo.toml", "$root\setup\Cargo.toml")) {
    if (-not (Test-Path $manifest)) { continue }
    $inSection = $false
    foreach ($line in Get-Content $manifest) {
        if ($line -match '^\s*\[(.+)\]\s*$') {
            $section = $Matches[1] -replace '\s', ''
            $inSection = $section -match '(^|\.)(dev-|build-)?dependencies$'
            if ($section -match '(^|\.)(dev-|build-)?dependencies\.(.+)$') { $found += $Matches[3] }
        }
        elseif ($inSection -and $line -match '^\s*([A-Za-z0-9_-]+)\s*=') { $found += $Matches[1] }
    }
}

$bad = @($found | Where-Object { $approved -notcontains $_ })
foreach ($dep in $bad) { Write-Host "check-deps: dependencia nao aprovada em DEPS.md: $dep" }
if ($bad.Count -gt 0) { exit 1 }
Write-Host "check-deps: ok ($($found.Count) dependencias, todas aprovadas)"
exit 0
