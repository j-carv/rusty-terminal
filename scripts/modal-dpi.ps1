# Roda tests\modal_dpi.rs no Windows real. O DPI e o da janela no monitor onde ela esta: para cobrir
# 100 %, 150 % e 200 %, troque a escala em Configuracoes > Sistema > Tela e rode de novo (o teste
# le o DPI do log da janela). O equivalente sob o Wine, com os tres DPIs seguidos, e
# scripts\modal-dpi.sh (que nao existe no Windows: la o Wine muda o LogPixels do prefixo).
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$env:RUSTFLAGS = '-D warnings'
# O rterm.exe do teste precisa da DLL do modal ao lado dele (como em verify.ps1).
cargo build -p rterm -p rusty-ui -p rusty-mods
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test --test modal_dpi -- --nocapture
exit $LASTEXITCODE
