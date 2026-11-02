#!/usr/bin/env bash
# Gera docs/screenshots/config-tui-*.png: as telas do rusty-config pintadas pelo renderizador GDI
# do proprio Rusty (examples/config_shot.rs), sob Wine.
#
# Por que nao rodar o rusty-config dentro da janela do Rusty: o conhost do Wine 9 embaralha a
# saida de TUIs que passa pelo ConPTY (ver docs/ENVIRONMENT.md e BLOCKED.md). Aqui o quadro VT
# gerado por `rusty-config --dump-vt` entra direto no nucleo do terminal, entao o PNG mostra
# exatamente o que o Rusty desenha para aqueles bytes (fonte, glifos, cores).
#
# Uso: scripts/demo/config-shots.sh   (WINEPREFIX isolado: ver docs/ENVIRONMENT.md)
# Telas: 100x30 (letreiro de 7 linhas), 80x27 (letreiro de 3 linhas) e 60x18 (cabecalho de texto).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="$ROOT/docs/screenshots"
WORK="$ROOT/target/shots"
WIN=x86_64-pc-windows-gnu
SHOT="$ROOT/target/$WIN/release/examples/config_shot.exe"
BIN="$ROOT/target/debug/rusty-config"
SHOWN_PATH='C:\Users\dev\AppData\Roaming\Rusty\rusty.conf'   # caminho neutro no titulo das capturas
mkdir -p "$OUT" "$WORK"
cd "$ROOT"

cargo build --quiet --bin rusty-config
cargo build --quiet --release --target "$WIN" --example config_shot

# Fonte com todos os glifos usados (caixas arredondadas, formas geometricas) no Wine.
cat >"$WORK/rterm.conf" <<'EOF'
[window]
cols = 100
rows = 30
[font]
family = "DejaVu Sans Mono"
size = 11
[cursor]
blink = false
EOF
cat >"$WORK/user.conf" <<'EOF'
[font]
size = 13.5

[cursor]
blink = false

[keys]
ctrl+t = new_tab
ctrl+shift+t = none
EOF

# nome-do-arquivo  tela-demo  tamanho
shot() {
  local name=$1 demo=$2 size=$3
  local cols=${size%x*} rows=${size#*x}
  "$BIN" --config "$WORK/user.conf" --demo "$demo" --script "" --size "$size" \
    --shown-path "$SHOWN_PATH" --dump-vt >"$WORK/$name.vt"
  WINEDEBUG=-all wine "$SHOT" "$WORK/rterm.conf" "$WORK/$name.vt" "$WORK/$name.bmp" "$cols" "$rows"
  convert "$WORK/$name.bmp" "$OUT/config-tui-$name.png"
  echo "config-shots: $OUT/config-tui-$name.png"
}

shot main main 100x30
shot theme-colors theme 100x30
shot theme-picker themes 100x30
shot colour color 100x30
shot font-picker font 100x30
shot shortcuts shortcuts 100x30
shot key-capture capture 100x30
shot key-conflict conflict 100x30
shot search search 100x30
shot unsaved confirm 100x30
shot light light 100x30
shot compact main 80x27
shot narrow main 60x18
shot narrow-themes themes 60x18

# Cabecalho com o letreiro em imagem (o terminal desenha imagens: --logo image), docs/screenshots/ui-images-logo.png.
"$BIN" --config "$WORK/user.conf" --demo main --logo image --script "" --size 100x30 \
  --shown-path "$SHOWN_PATH" --dump-vt >"$WORK/images-logo.vt"
WINEDEBUG=-all wine "$SHOT" "$WORK/rterm.conf" "$WORK/images-logo.vt" "$WORK/images-logo.bmp" 100 30
convert "$WORK/images-logo.bmp" "$OUT/ui-images-logo.png"
echo "config-shots: $OUT/ui-images-logo.png"

# Ampliacao so do letreiro RUSTY (cabecalho de 40 colunas x 7 linhas do 100x30), para conferir o detalhe:
# LOGO_PREVIEW=/caminho/logo.png scripts/demo/config-shots.sh
if [ -n "${LOGO_PREVIEW:-}" ]; then
  img_w=$(identify -format '%w' "$OUT/config-tui-main.png")
  img_h=$(identify -format '%h' "$OUT/config-tui-main.png")
  convert "$OUT/config-tui-main.png" -crop "$((img_w * 43 / 100))x$((img_h * 7 / 30))+0+0" +repage \
    -filter point -resize 400% "$LOGO_PREVIEW"
  echo "config-shots: $LOGO_PREVIEW"
fi
