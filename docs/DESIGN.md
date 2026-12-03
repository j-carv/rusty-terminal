# Design da interface do Rusty (rterm)

Especificação visual e de interação da janela. A interface moderna é prioridade do usuário. Este documento é a fonte
da verdade para a camada de janela (`src/platform/`); a geometria pura está em `src/core/chrome.rs` e as cores em
`src/core/chrome/palette.rs`, ambos com testes que garantem o que está escrito aqui.

Direção: inspirada no Fluent do Windows 11, escura, calma e nítida, como um Windows Terminal bem acabado, mas com
identidade própria (paleta "Rusty": grafite com acento ferrugem). Tudo é definido a **96 DPI** e escalado
(`ChromeMetrics::scaled(dpi)`: `round(valor * dpi / 96)`; 96, 120, 144 e 192 DPI são os casos testados).

## 1. Wireframe (janela restaurada, 96 DPI)

```
 0         8                      250 252                 ... 862     908     954  1000
 +-----------------------------------------------------------------------------------+ y=0
 |  (margem superior 4 px: área de arrastar)                                         |
 |  ,--------------------,  ,----------------,  [ + ]   . . . . . .  [ - ][ o ][ x ] | y=4
 | /  * PowerShell    [x]  \/   cmd       [x] \                       46x32 cada     |
 |/ (aba ativa: cor do      (aba inativa:                                           | |
 ||   terminal, sem borda    transparente,                                            | |
 ||   embaixo)               texto "muted")                                          | y=32
 +-+----------------------------------------------------------------------------+-+
 | |  8 px de padding                                                           |#| <- scrollbar overlay
 | |   C:\Users\voce> _                                                         |#|    (4 px, 8 px no hover)
 | |                                                                            | |
 | |   (grade de caracteres; sobra de pixels distribuída dos dois lados)        | |
 | |                                                                            | |
 +-+----------------------------------------------------------------------------+-+
   ^ borda de redimensionar invisível (6 px) em volta de toda a janela
```

Com splits (aba ativa com 2 painéis):

```
 +--------------------------------+-+--------------------------------+
 |##############################  |1|  (painel sem foco: sem borda)  |
 |# painel focado: anel de 2 px  #|p|                                |
 |# acento, texto a 6 px do anel #|x|                                |
 +--------------------------------+-+--------------------------------+
```

Busca (M6 UI), flutuando no canto superior direito do painel:

```
                          ,------------------------------------------.
                          | texto buscado_         3/17  Aa  [^] [v] [x]|   360 x 40, raio 8
                          '------------------------------------------'
```

## 2. Paleta

Duas paletas em `src/core/chrome/palette.rs` (`RUSTY_DARK`, `RUSTY_LIGHT`). Ainda não são temas embutidos: serão
registrados em `config.rs` quando o arquivo estiver livre; até lá a camada de janela pode usá-las direto. Os
contrastes são WCAG 2.x (luminância relativa, `(L1 + 0,05) / (L2 + 0,05)`) e estão cobertos por testes.

### 2.1 Rusty Dark (padrão)

| Papel | Hex | Uso |
| --- | --- | --- |
| `background` | `#16181D` | fundo do terminal e da aba ativa |
| `strip` | `#0F1115` | fundo da faixa de título (um pouco mais escuro que o conteúdo) |
| `foreground` | `#D7DAE0` | texto padrão, título da aba ativa |
| `muted` | `#8B93A1` | título de aba inativa, glifos dos botões, contador da busca |
| `hover` | `#1F232A` | fundo de aba inativa e de botão sob o mouse |
| `border` | `#2A2F38` | divisória de split, contorno da caixa de busca |
| `accent` | `#E8743B` | borda do painel focado, cursor, detalhe da aba ativa |
| `selection` | `#5F3828` | seleção (acento a 35% sobre o fundo, opaco) |
| `cursor` | `#E8743B` | cursor |
| botão fechar (hover) | `#C42B1C` / glifo `#FFFFFF` | igual nos dois temas |

Contrastes: `foreground`/`background` **12,68** (alvo >= 7); `foreground`/`strip` 13,49; `foreground`/`hover` 11,26;
`foreground`/`selection` 7,20; `muted`/`background` 5,74; `muted`/`strip` 6,11; `muted`/`hover` 5,09 (alvo >= 4,5);
`accent`/`background` 5,91; `accent`/`strip` 6,29; glifo branco/`#C42B1C` 5,66.

ANSI (contraste contra `background`; alvo >= 3, exceto o preto):

| # | Nome | Hex | Contraste | # | Nome | Hex | Contraste |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | black | `#262A33` | 1,24 (isento) | 8 | bright black | `#636B7D` | 3,32 |
| 1 | red | `#E5646E` | 5,39 | 9 | bright red | `#F2858D` | 7,20 |
| 2 | green | `#7FC26B` | 8,31 | 10 | bright green | `#9AD883` | 10,59 |
| 3 | yellow | `#E0B15A` | 8,97 | 11 | bright yellow | `#EBC878` | 11,05 |
| 4 | blue | `#5B9EE8` | 6,34 | 12 | bright blue | `#7CB6F2` | 8,31 |
| 5 | magenta | `#B887E0` | 6,41 | 13 | bright magenta | `#CDA2EE` | 8,46 |
| 6 | cyan | `#4FBFC7` | 8,13 | 14 | bright cyan | `#6FD3DA` | 10,15 |
| 7 | white | `#C5CAD3` | 10,79 | 15 | bright white | `#F2F4F8` | 16,13 |

O "bright black" (usado por muitos programas para comentários e texto apagado) foi clareado até 3,32 para continuar
legível, mesmo isento pela regra.

### 2.2 Rusty Light

| Papel | Hex |
| --- | --- |
| `background` (e aba ativa) | `#FAFAF8` |
| `strip` | `#E6E8EC` |
| `foreground` | `#1F2328` |
| `muted` | `#5B6370` |
| `hover` | `#F1F2F5` |
| `border` | `#D0D4DB` |
| `accent` / `cursor` | `#C4521A` |
| `selection` | `#ECD0C0` |

No claro a hierarquia de claridade é aba ativa (mais clara) > hover > faixa. Contrastes: `foreground`/`background`
**15,12**; `foreground`/`strip` 12,88; `foreground`/`selection` 10,80; `muted`/`background` 5,80; `muted`/`strip` 4,94;
`muted`/`hover` 5,42; `accent`/`background` 4,40; `accent`/`strip` 3,75.

ANSI (todos >= 3 contra o fundo claro, inclusive preto e branco):

| # | Hex | Contraste | # | Hex | Contraste |
| --- | --- | --- | --- | --- | --- |
| 0 black | `#2B2F38` | 12,83 | 8 bright black | `#6B7280` | 4,63 |
| 1 red | `#C2303B` | 5,32 | 9 bright red | `#D6454F` | 4,17 |
| 2 green | `#2E7D32` | 4,91 | 10 bright green | `#3F9142` | 3,76 |
| 3 yellow | `#946200` | 5,02 | 11 bright yellow | `#A56F00` | 4,12 |
| 4 blue | `#1F5FBF` | 5,83 | 12 bright blue | `#2F73D8` | 4,40 |
| 5 magenta | `#8A3FC4` | 5,60 | 13 bright magenta | `#9E55D8` | 4,24 |
| 6 cyan | `#0E7C86` | 4,73 | 14 bright cyan | `#1594A0` | 3,48 |
| 7 white | `#5B6370` | 5,80 | 15 bright white | `#1F2328` | 15,12 |

Decisão: no tema claro "white" (7) e "bright white" (15) são cinzas escuros de propósito. Um "branco" real sumiria no
fundo claro; assim o texto que pede branco continua legível. Programas que dependem de fundos "white" para
vídeo reverso ficam escuros, o que é o comportamento esperado de um tema claro.

## 3. Métricas (96 DPI)

Todas em `ChromeMetrics` (nomes dos campos entre parênteses).

| Item | Valor |
| --- | --- |
| Altura da faixa (`strip_h`) | 32 px |
| Margem acima das abas (`top_margin`) | 4 px restaurada, **0 maximizada** |
| Recuo antes da primeira aba (`left_inset`) | 8 px |
| Espaço entre abas (`tab_gap`) | 2 px |
| Largura da aba (`tab_min_w` / `tab_max_w`) | 96 / 240 px |
| Raio dos cantos superiores da aba (`tab_radius`) | 8 px |
| Padding horizontal da aba (`tab_pad_x`) | 12 px |
| Caixa do indicador (`indicator_size`, `indicator_gap`) | 12 px, folga de 6 px |
| Botão fechar da aba (`close_size`, `close_margin`) | 20 px, a 6 px da borda direita; glifo de 10 px |
| Botão nova aba (`new_tab_w`) | 32 px de largura, altura da aba |
| Setas de overflow (`arrow_w`) | 24 px cada |
| Área de arrastar reservada (`drag_reserve`) | 40 px entre as abas e os botões |
| Botões de legenda (`caption_w`) | 46 x 32 px cada (métrica do Windows 11) |
| Borda de redimensionar (`resize_border`) | 6 px (cantos: 18 px ao longo de cada lado) |
| Padding da grade (`padding`) | 8 px (configurável por `[window] padding`, definido a 96 DPI) |
| Recuo do painel com splits (`pane_inset`) | 4 px |
| Divisória (`divider_w`) / borda de foco (`focus_border`) | 1 px / 2 px |
| Scrollbar (`sb_idle_w`, `sb_hover_w`, `sb_margin`, `sb_min_thumb`, `sb_hot_w`) | 4 px, 8 px, 2 px, 24 px, zona sensível de 14 px |
| Caixa de busca (`search_w`, `search_h`, `search_margin`, `search_radius`) | 360 x 40 px, margem 12 px, raio 8 px (ver 4.8) |

Largura mínima da janela (`min_window_width()`): uma aba mais as duas setas, o botão de nova aba, a área de arrastar e
os três botões de legenda = 366 px a 96 DPI. A camada de janela deve usá-la em `WM_GETMINMAXINFO`. Abaixo disso os
botões de legenda continuam ganhando o teste de acerto (`hit_test` os verifica primeiro), então fechar e minimizar
nunca ficam inalcançáveis.

Fonte do terminal: **Cascadia Mono 12 pt**, depois Cascadia Code, depois Consolas. A suavização é a de `[font] antialias`:
`grayscale` (padrão; tons de cinza nos dois eixos, como o padrão do Windows Terminal), `cleartype` (subpixel; o ClearType
do GDI não suaviza no eixo vertical, então curvas e diagonais ficam com degraus, o que é mais visível na Cascadia) ou
`none`. Uma fonte cuja tabela `gasp` recusa cinza no tamanho pedido (Courier New, Lucida Console) sai em ClearType,
porque o GDI a desenharia sem suavização nenhuma. A UI da
faixa usa **Segoe UI Variable** (fallback Segoe UI) a 9 pt (12 px a 96 DPI) e mede o texto com a fonte real.
Glifos que a fonte do terminal não tem (CJK, símbolos, ícones, emoji) vêm de fontes de fallback pedidas sob demanda, encaixadas na célula
(`[font] fallback` primeiro, depois a cadeia por script e as Nerd Fonts instaladas; emoji sem cor, porque cor exige DirectWrite):
`PROGRESS.md`, "M10b — fallback de fonte".

## 4. Componentes

### 4.1 Faixa de título

Altura 32 px, fundo `strip`. Da esquerda para a direita: recuo, abas, botão "+", área de arrastar, três botões de
legenda. A faixa inteira que não é controle (inclusive a margem acima das abas e os 2 px entre abas) é área de
arrastar (`Hit::Caption`). A barra de título do sistema é removida (`WM_NCCALCSIZE` devolve a área cliente inteira).

### 4.2 Abas

- **Geometria:** altura = faixa menos a margem superior (28 px restaurada, 32 px maximizada; maximizada as abas
  encostam no topo da tela, o que facilita acertá-las). Cantos superiores arredondados com raio 8 px, cantos
  inferiores retos.
- **Largura:** `clamp((espaço - gaps) / n, 96, 240)`; a sobra de pixels vai um a um para as primeiras abas, então as
  larguras diferem no máximo 1 px.
- **Overflow (regra simples, documentada):** quando `n * 96 + (n - 1) * 2` não cabe, as abas ficam com 96 px e só
  aparecem as que cabem a partir de `scroll`; duas setas de 24 px (`◀ ▶`) surgem logo depois da última aba visível,
  seguidas do botão "+". As abas visíveis dividem o espaço sem sobra. `scroll` é limitado (a última página fica
  cheia) e a camada de janela chama `scroll_to_reveal` ao trocar de aba para manter a ativa visível. Roda do mouse
  sobre a faixa também rola. Uma única aba é espremida (até 48 px) em vez de gerar setas. Abaixo de 72 px a aba
  perde o botão fechar e o indicador e mostra só o título.
- **Estados:**

| Estado | Fundo | Texto | Detalhes |
| --- | --- | --- | --- |
| Ativa | `background` (funde com o terminal, sem linha divisória embaixo) | `foreground` | botão "×" sempre visível; filete de acento de 2 px no topo, com cantos arredondados |
| Inativa | transparente (cor da faixa) | `muted` | "×" só no hover |
| Inativa, hover | `hover` | `foreground` | "×" visível |
| Pressionada | `hover` clareado 6% | igual ao hover | começa o arrasto após 4 px de movimento |
| Atividade (saída nova em aba de fundo) | igual à inativa | igual | ponto de 6 px (`accent`) na caixa do indicador, à esquerda do título |
| Bell em aba de fundo | igual à inativa | igual | ícone de sino (glifo Segoe, ou desenhado) em `muted`; vence o ponto |

  O indicador some ao ativar a aba (a camada de janela limpa `activity` e `bell`). A caixa de texto do título tem
  largura fixa (não muda quando o "×" aparece no hover); o título é cortado com "…" por `ellipsize`, que recebe um
  callback de medição para usar a fonte real, e é desenhado centralizado verticalmente.
- **Botão "×" da aba:** quadrado de 20 px, glifo de 10 px; no hover do botão, fundo `hover` com cantos arredondados
  de 4 px (na aba ativa um pouco mais claro). Clique fecha a aba.

### 4.3 Botão de nova aba

32 px de largura, mesma altura das abas, logo depois da última aba (a 2 px) ou, em overflow, depois das setas. Glifo
"+" (Segoe Fluent `U+E710`) de 10 px em `muted`; hover: fundo `hover` com cantos de 6 px e glifo em `foreground`.
Clique abre aba nova; clique direito abre o menu de perfis (quando existir).

### 4.4 Botões de legenda

46 x 32 px, colados à direita, na ordem minimizar, maximizar/restaurar, fechar. Glifos da fonte **Segoe Fluent
Icons** (Windows 11), com fallback para **Segoe MDL2 Assets** (Windows 10) e, se nenhuma existir, linhas desenhadas
(traço de 10 px; quadrado de 10 px; dois quadrados sobrepostos; "X" de 10 px, todos com 1 px a 96 DPI, `muted`).

| Botão | Glifo Segoe | Normal | Hover | Pressionado |
| --- | --- | --- | --- | --- |
| Minimizar | `U+E921` ChromeMinimize | glifo `foreground`, fundo transparente | fundo `hover` | fundo `hover` clareado |
| Maximizar | `U+E922` ChromeMaximize | idem | idem | idem |
| Restaurar | `U+E923` ChromeRestore | idem | idem | idem |
| Fechar | `U+E8BB` ChromeClose | idem | fundo `#C42B1C`, glifo `#FFFFFF` | fundo `#C42B1C` a 80%, glifo branco a 70% |

O botão de maximizar responde `HTMAXBUTTON` em `WM_NCHITTEST` para os Snap Layouts do Windows 11 aparecerem no hover.
Fora de foco os glifos ficam em `muted` com 60% de intensidade.

### 4.5 Área de conteúdo e padding

`body_rect` é tudo abaixo da faixa; `content_rect` tira 8 px de cada lado. `grid_fit` cabe o maior número inteiro de
células e **centraliza a sobra** (menos de uma célula por eixo) dos dois lados, de modo que a grade nunca encosta numa
borda. A camada de janela pinta a área toda com `background`, então a sobra parece padding extra. Com splits, cada
painel usa o mesmo padding de 8 px dentro do seu retângulo (ver 4.7; o `pane_inset` de 4 px da primeira versão deste
documento ficou curto demais para o anel de foco, e com 8 px o texto não muda de lugar quando um painel é dividido).

### 4.6 Scrollbar overlay

Trilho fino sobre a borda direita do painel (não ocupa colunas da grade). Espessura 4 px em repouso, 8 px no hover
ou arrasto, a 2 px das bordas, cantos totalmente arredondados (raio = metade da espessura). O GDI não tem alfa, então
o polegar é uma cor sólida calculada com `palette::blend(muted, background, alpha)`: alfa 110/255 em repouso e
170/255 no hover/arrasto. Não há trilho desenhado; só o polegar aparece. Comprimento mínimo do polegar 24 px.

**Visibilidade** (`scrollbar_visible`): enquanto houver scrollback rolado (`display_offset > 0`), enquanto o mouse
estiver na zona sensível (14 px na borda direita) ou arrastando, e por 1200 ms após a última rolagem. A camada de
janela usa um timer de um disparo para o desaparecimento (nada de timer ocioso). `scrollbar` devolve `None` quando
não há scrollback (e nada é desenhado).

Interação (`scrollbar_hit`): clique no polegar começa o arrasto (`scrollbar_drag` converte o y do mouse em linha
inicial sem pular, usando o deslocamento de pegada); clique no trilho acima ou abaixo rola uma página nessa direção.

### 4.7 Splits

- **Divisória:** 1 px na cor `border`; a zona de arrasto é mais larga (±3 px em volta, a 96 DPI, calculada pela camada
  de janela). Sob o ponteiro, ou arrastada, a divisória ganha um toque de `accent` (55% sobre `border`, mistura manual).
  O cursor vira o de redimensionar (`IDC_SIZEWE` ou `IDC_SIZENS`).
- **Foco: decisão = anel de acento de 2 px no painel focado**, desenhado na borda do retângulo do painel, na folga que o
  padding de 8 px deixa em volta do texto (o texto fica a 6 px do anel). Justificativa: custa quatro `FillRect`, não
  depende das cores que o aplicativo imprime (escurecer painéis sem foco exigiria remapear a cor de cada célula no
  renderizador e falha com TUIs coloridos), funciona igual nos temas claro e escuro e o acento fica reservado a esse
  sinal (e ao cursor). Os cantos são suavizados tirando os três pixels mais externos de cada um (sem antialias, lê como
  um raio pequeno). O anel só aparece quando a aba tem 2 ou mais painéis; com um painel só (ou com ele ampliado) nada
  é desenhado. Painéis sem foco mostram o cursor oco e parado.
- **Padding por painel:** o mesmo de 8 px da janela (`[window] padding`), em todos os lados; o texto de um painel não
  se mexe quando ele é dividido. Sem título, rótulo ou legenda por painel.
- **Sem flicker:** divisórias e anéis são pintados no buffer de trás só quando mudam; ao arrastar uma divisória só os
  painéis cujo retângulo mudou são apagados e redesenhados, e a janela nunca é apagada (`WM_ERASEBKGND` é ignorado).
- **Ampliar (`toggle_zoom_pane`, `alt+shift+z`):** o painel focado ocupa a aba; os outros continuam vivos e lendo seu
  PTY, sem serem redimensionados. Qualquer divisão, fechamento ou mudança de foco mostra todos de novo.
- **Tamanho mínimo:** um painel não fica com menos de 6 linhas de texto mais o padding (cerca de 100 px nos dois
  eixos); dividir um painel pequeno demais não faz nada e arrastar ou redimensionar pelo teclado para no mínimo.
- Foco por clique (o clique também vale para o painel que acabou de ganhar o foco), `Alt`+setas e o redimensionar por
  teclado (`Alt+Shift`+setas, passo de 5%) vêm de `layout.rs`. Sem painel vizinho naquela direção (ou com um painel
  só) a tecla segue para o programa, como se não tivesse atalho (`Alt+←` continua sendo `ESC b` no readline).
- A roda gira o painel sob o ponteiro, focado ou não; o movimento do mouse só é reportado ao programa do painel focado.

### 4.8 Caixa de busca (M6 UI)

Flutuante no canto superior direito do painel (o painel focado, ou qualquer painel com a caixa aberta), a 12 px das
bordas, 360 x 40 px (320 na primeira versão: o campo ficava curto), raio 8 px, fundo `hover`, contorno de 1 px
`border` e, por fora, um contorno de 1 px em preto (70/255 no escuro, 30/255 no claro; sem alfa real: mistura
manual). Sem lupa, sem rótulo e sem dica: o campo vazio mostra só o cursor. Tudo é derivado da altura: padding
`h/6`, botões quadrados de `h - 2 * padding` (28 px), contador com `1,5 h` de largura. Em painéis estreitos a caixa
encolhe e some abaixo de 2/3 da largura (o painel não tem o que mostrar).

Conteúdo, da esquerda para a direita: campo de texto (`foreground`, seleção `selection`, cursor de 1 px que não
pisca: a caixa não precisa de timer), contador em `muted` alinhado à direita, o botão `Aa` (maiúsculas; `muted`,
com fundo e texto `accent` quando ligado) e três botões de ícone, "anterior" (`U+E70E`), "próximo" (`U+E70D`) e
"fechar" (`U+E711`), em `muted`; com o ponteiro em cima o fundo é `border` e o glifo `foreground`; apertado, o fundo
é `foreground` a 16% sobre `hover`. O contorno ganha um toque de acento (35%) enquanto o campo tem o teclado.
O contador é `3/17`; `3/999+` no teto; `3/12+` enquanto a contagem roda; `0/0` sem ocorrências (apagado) e `—`
com o campo vazio (apagado). O ponteiro sobre o campo vira I-beam.

Realce na grade (`MATCH_TINT` etc. em `render.rs`): ocorrências com `accent` a 27% sobre o fundo da própria célula
(mistura manual, o texto fica como está; cai para o `foreground` se o contraste cair abaixo de 3); a ocorrência
atual em `accent` sólido com a cor mais legível dos dois (`background` ou `foreground`) por cima; seleção e
ocorrência coexistem (a seleção ganha 35% de acento onde há ocorrência por baixo) e a atual vence a seleção. Uma
ocorrência que quebrou entre linhas é realçada em cada linha (fim da primeira, linhas inteiras, começo da última).
Na barra de rolagem aparecem tracinhos de acento (2 px, 67%; a atual um pouco mais forte) para cada ocorrência
contada, só enquanto a caixa está aberta e a contagem terminou; a barra fica visível nesse período.

Teclas (com o teclado na caixa): digitar, `Backspace`/`Delete`/setas/`Home`/`End` (com `Shift` selecionam),
`Ctrl+A`, `Ctrl+V`/`Shift+Insert` (primeira linha da área de transferência), `Enter`/`F3`/`↓` = próxima,
`Shift+Enter`/`Shift+F3`/`↑` = anterior, `Alt+C` = maiúsculas, `Esc` = fecha e devolve o foco ao terminal. A
primeira ocorrência ao digitar é a mais próxima do fim da tela (para cima); depois o ponto de partida é a
ocorrência atual. Mouse: clique num botão (dispara ao soltar sobre ele), clique no campo (posiciona o cursor); clique
fora da caixa mantém a caixa mas devolve o teclado ao terminal (o clique segue para a seleção etc.).

### 4.9 Seleção e cursor

Seleção: fundo `selection` com o texto na cor original da célula (os contrastes foram verificados contra
`foreground`). Cursor: bloco `accent` com o caractere desenhado na cor de fundo; barra e sublinhado de 2 px; pisca
só com a janela em foco (regra do projeto). Cursor sem foco: contorno de 1 px em `accent`.

### 4.10 Marcas de comando, alertas e links (M10a)

Tudo discreto: nada é desenhado no texto, nenhum rótulo nem dica.

- **Marcas na barra de rolagem:** um tracinho por comando terminado (prompt `A` seguido de `C` e `D`; Enter num prompt vazio não conta), com a
  largura do trilho e 2 px de altura (como os tracinhos da busca, que ficam por cima). Deu certo: `muted` a 150/255 sobre o fundo; falhou
  (código ≠ 0): o vermelho do tema (`ansi[1]`) a 235/255. Só existem com a barra visível (rolada, hover ou os 1200 ms depois de rolar) e fazem parte
  do "formato" da barra: mudar uma marca repinta as linhas, e com a barra escondida nada é calculado. `[shell_integration] marks = false` desliga.
- **Bolinha da aba:** a mesma bolinha de atividade (§4.2); depois de um comando longo que falhou ela é o vermelho do tema (`ansi[1]`) em vez do
  acento. Limpa quando a aba vem para a frente. Sem balões nem toasts (exigiriam COM/WinRT): o aviso é o piscar do botão na barra de tarefas
  (`FlashWindowEx`, `FLASHW_TRAY | FLASHW_TIMERNOFG`, só com a janela sem foco e uma vez por vez) mais a bolinha, e para ao ganhar foco.
- **Links:** com **Ctrl** segurado o link sob o ponteiro ganha um sublinhado de 1 px (escalado) na cor de acento, desenhado por cima da linha já pintada, e
  o ponteiro vira a mão do sistema (`IDC_HAND`). Ctrl+clique abre. Sem Ctrl nada muda (seleção, relatório do mouse). Com um programa que usa o
  mouse (vim, tmux...) o terminal não toma o Ctrl+clique: quem quiser abrir o link segura Ctrl+Shift, como o Shift que já devolve o mouse ao terminal.
- **Segurança dos links:** só `http`, `https`, `file` e `mailto` abrem (de OSC 8 e do texto da tela). `file:` só com caminho local que existe e que
  não seja programa (`exe`, `bat`, `cmd`, `ps1`, `lnk`, `msi`...: abri-lo o executaria). Nada passa por `cmd /c`: o editor de `path:linha:col` recebe
  os argumentos pelo `ShellExecuteW` e um caminho com `& | < > ^ % "` é recusado.
- **Prompt:** `ctrl+shift+up/down` põem o prompt anterior/seguinte na primeira linha da vista (depois do último, volta à tela viva); sem marcas, ou na
  tela alternativa, a tecla segue para o programa. `ctrl+shift+o` copia a saída do último comando (CRLF) sem deixar seleção.

## 5. Regras de interação

- **Hover:** a camada de janela guarda o último `Hit` e só redesenha a região afetada quando ele muda. Usa
  `TrackMouseEvent(TME_LEAVE | TME_NONCLIENT)` para limpar o hover ao sair; nada de timer.
- **Pressionar:** botão pressiona no `WM_LBUTTONDOWN` e dispara no `WM_LBUTTONUP` se o ponteiro ainda estiver no mesmo
  botão (capture do mouse no meio tempo).
- **Clique esquerdo na aba:** seleciona. **Botão do meio** na aba: fecha. **Clique no "×":** fecha. Fechar a última
  aba fecha a janela.
- **Arrastar aba para reordenar:** após 4 px de movimento, a aba segue o ponteiro (desenhada com 90% de opacidade,
  sem alfa real: cor mista) e as outras deslizam. A cada movimento a camada de janela chama
  `drag_target(layout, arrastada, x)`; se o resultado difere do índice atual, chama `Tabs::move_tab(arrastada, alvo)` e
  continua arrastando a partir do alvo. A regra é "número de outras abas cujo centro está à esquerda do ponteiro",
  então a troca acontece ao cruzar o centro do vizinho e não oscila. `Esc` cancela e devolve a ordem original. Soltar
  a mais de 40 px abaixo da faixa não faz nada (destacar abas é fora do escopo).
- **Duplo clique na área de arrastar (`Hit::Caption`):** maximiza ou restaura.
- **Clique direito na área de arrastar:** menu do sistema (`GetSystemMenu` + `TrackPopupMenu`), com Restaurar,
  Mover, Tamanho, Minimizar, Maximizar, Fechar. Clique direito numa aba: a aba vira a ativa e abre o menu da aba (New tab,
  Move left/right, Close tab, Close other tabs; `core::menu::tab_menu`). Renomear e duplicar não existem.
- **Arrastar a área de arrastar:** `HTCAPTION` (o sistema move a janela, inclusive com Aero Snap).
- **Bordas:** `border_hit` devolve a borda ou canto; a camada de janela o converte em `HTTOP`…`HTBOTTOMRIGHT`.
  Maximizada não há bordas. A borda superior fica dentro da faixa, por cima dos 4 px de margem.
- **Roda do mouse:** sobre a faixa rola as abas em overflow; sobre o painel rola o scrollback.
- **Atalhos:** os padrões reais estão em 6.2 (`Ctrl+Shift+T` nova aba, `Ctrl+Tab` percorre, `Ctrl+Alt+1..9` seleciona); este texto
  da especificação original (`Ctrl+T`, `Ctrl+W`, `Ctrl+1..9`) não vale mais.
- **Foco da janela:** sem foco a faixa escurece levemente (texto das abas e dos botões em 60%).

## 6. Notas para a camada de janela

- `WM_NCCALCSIZE` (wparam = TRUE): devolver 0 sem alterar o retângulo faz a área cliente cobrir a janela toda.
  Maximizada, o sistema estende a janela além do monitor pelo tamanho da borda: reduzir o retângulo por
  `GetSystemMetricsForDpi(SM_CXSIZEFRAME) + SM_CXPADDEDBORDER` (e o topo por `SM_CYSIZEFRAME` + padded).
- `WM_NCHITTEST`: primeiro `border_hit` (só restaurada); depois `hit_test` na faixa: `Hit::Maximize` -> `HTMAXBUTTON`,
  `Hit::Caption` -> `HTCAPTION`, o resto -> `HTCLIENT`. Com `HTMAXBUTTON` o hover e os cliques chegam como
  `WM_NCMOUSEMOVE`/`WM_NCLBUTTONDOWN`/`WM_NCLBUTTONUP`: engolir o `DOWN` (devolver 0) e tratar o `UP` com
  `SC_MAXIMIZE`/`SC_RESTORE`. Mínimo e fechar tratam o clique no cliente.
- `DwmExtendFrameIntoClientArea` com margem superior de 1 px mantém a sombra e o contorno do DWM; no Windows 11,
  `DwmSetWindowAttribute(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND)` mantém os cantos arredondados. Para o menu
  do sistema e a cor do contorno em modo escuro: `DWMWA_USE_IMMERSIVE_DARK_MODE`, `DWMWA_BORDER_COLOR` (`border`) e
  `DWMWA_CAPTION_COLOR` (`strip`).
- DPI: `WM_DPICHANGED` recria `ChromeMetrics::scaled(dpi)`, a fonte e o back buffer; os retângulos da faixa são
  recalculados a cada `WM_SIZE`, troca de aba, de título ou de estado de maximizada (`layout_strip` é barato: sem
  alocação além do `Vec` de abas visíveis).
- Pintura: faixa e corpo usam as regiões sujas já existentes; o hover de aba ou botão invalida só o retângulo dele.
- Texto: medir com `GetTextExtentPoint32W` na fonte da UI e passar a medição como callback a `ellipsize`.

## 6.1 Desvios da implementação (UI.2)

- **Scrollbar x borda de redimensionar.** O polegar fica dentro dos 6 px da borda da direita (margem de 2 px), então a borda
  cede enquanto a scrollbar está visível (`HTCLIENT`), menos nos 2 px mais externos e nos cantos. Sem scrollbar visível a
  borda da direita vale inteira.
- **Aba única.** Com uma só aba, o corpo da aba é `HTCAPTION` (arrastar a aba move a janela, duplo clique maximiza); o "×" e
  o "+" continuam cliques de cliente. Com abas de verdade (M7) o corpo da aba volta a ser cliente.
- **Ícone na aba.** O ícone do aplicativo (16 px escalado) aparece à esquerda do título, dentro da caixa de texto da aba.
- **Fonte da faixa.** Segoe UI Variable Text, Segoe UI Variable, Segoe UI e depois Inter (só aparece onde estiver instalada,
  por exemplo sob o Wine do container de desenvolvimento); sem nenhuma, o GDI substitui por uma sem serifa.
- **Paleta da faixa de temas que não são Rusty.** `platform/theme.rs` deriva faixa, hover, borda e texto secundário do fundo,
  do texto e do cursor (o acento é a cor do cursor); Rusty Dark e Rusty Light usam as cores desta especificação.
- **Rolagem que conta para o linger.** Saída nova com a vista rolada move o offset junto com o histórico e não acende a
  scrollbar; só rolar de verdade (roda, teclas, arrasto, clique no trilho, voltar ao fim ao digitar) acende.
- **Maximizada.** `WM_NCCALCSIZE` reduz o retângulo pela moldura de redimensionar (`SM_CXSIZEFRAME` + borda acolchoada); não
  há compensação de 1 px para barra de tarefas oculta automaticamente (validar no Windows real).
- **Sem foco.** A faixa mantém a cor, e texto e glifos caem para 60% (o filete de acento da aba não escurece).

## 6.2 Desvios da implementação (M7, abas)

A faixa segue o que está escrito nas seções 4 e 5; o que mudou ou foi decidido ao ligar as abas à janela (`window/tabs.rs`,
`window/frame.rs`, `render/chrome.rs`):

- **Poucos elementos, nenhum extra.** Ícone, título, "×" (só na ativa e no hover) e o "+". Sem contador, selo, rótulo ou botão
  novo. O clique direito no "+" abre o menu de perfis e o clique direito numa aba, o menu da aba (os dois com o desenho temático de `window/popup.rs`).
- **Menus de contexto (painel, aba, perfis).** Um popup do sistema (`TrackPopupMenu`) com todos os itens `MF_OWNERDRAW`: a janela mede (`WM_MEASUREITEM`) e pinta (`WM_DRAWITEM`) cada um em `render/chrome/menu.rs`. Fundo `strip` (também o pincel do popup, `SetMenuInfo` + `MNS_NOCHECK`), item sob o ponteiro/teclas em `hover` com recuo de 3 px, rótulo em `foreground` (`muted` se desabilitado), atalho em `muted` alinhado à direita, separador de 1 px em `border`. Medidas em `core::menu::Sizes` (96 DPI: 14 px laterais, 6 px verticais, 28 px entre rótulo e atalho, largura mínima 160 px), escaladas pelo DPI. O que entra em cada menu é decidido em `core::menu` (`pane_menu`, `tab_menu`, `profile_menu`). A moldura do popup é a do sistema; sem submenus (a seta do sistema não segue o tema).
- **Ícone da aba.** Todas mostram o ícone do aplicativo, a menos que o perfil peça outro (`[profile.<nome>] icon = rusted | forged
  | <arquivo.ico>`, carregado no tamanho do DPI na primeira vez que a aba é pintada). Em aba estreita (menos de 56 px sobrando para
  o título) o ícone some e o título ganha o espaço.
- **Atividade e sino no lugar do ícone.** O ponto de 6 px (`accent`) e o sino de 11 px (`muted`, vence o ponto) são desenhados à mão
  (sem fonte) no lugar do ícone, então o título não anda quando aparecem. Saída de uma aba nova nos primeiros 1,5 s é o shell
  subindo, não atividade. Ativar a aba apaga os dois.
- **Título.** O que o programa define por OSC 0/2. ConPTY começa todo console com o caminho do executável (`C:\...\cmd.exe`):
  um título que é só o caminho de um programa vira o nome do perfil ou do shell (`PowerShell`, `Windows PowerShell`,
  `Command Prompt`, ou o nome do arquivo). O título da janela é o da aba ativa.
- **Clique e arrasto.** A aba é selecionada ao pressionar (não ao soltar) e já pode ser arrastada; "×" e "+" disparam ao soltar.
  Com mais de uma aba o corpo da aba é cliente (com uma só continua `HTCAPTION`, ver 6.1). Arrastando, a aba solta do encaixe e
  segue o ponteiro com 90% de cor sobre a faixa e um filete de 1 px (`border`) que a destaca (GDI não tem sombra); as outras trocam
  de lugar ao cruzar o centro (sem animação: nada de timer). `Esc` desfaz, soltar fica onde está. A faixa rola para manter a aba
  arrastada visível.
- **Overflow.** Setas `‹ ›` (esmaecidas quando não há mais para onde rolar), roda do mouse sobre a faixa (uma aba por passo) e
  `scroll_to_reveal` ao ativar ou mover a aba. Em abas de 96 px o título tem cerca de 50 px: é o piso da especificação.
- **Fechar.** A vizinha da direita assume (a da esquerda se era a última). Fechar a última aba fecha a janela, e o filho que
  sai fecha a própria aba, também em segundo plano.
- **Atalhos.** `Ctrl+Shift+T` nova aba, `Ctrl+Shift+W` fecha (com um painel por aba, `close_pane` é `close_tab`), `Ctrl+Tab` e
  `Ctrl+Shift+Tab` percorrem, `Ctrl+Shift+PageUp/PageDown` movem a aba, `Ctrl+Alt+1..9` selecionam (9 = última),
  `Ctrl+Shift+1..9` abrem a aba com o perfil N. Os `Ctrl+T`, `Ctrl+W` e `Ctrl+1..9` da seção 5 ficam livres para os programas
  (readline e PSReadLine usam `Ctrl+W`).
- **Nova aba na mesma pasta.** Começa na pasta que o shell da aba ativa informou (OSC 7/9;9), senão na `cwd` do perfil, senão na
  home. Uma pasta que não existe mais é pulada.

## 6.3 Desvios da implementação (M8, splits)

- **Um painel por sessão, o focado "dentro" do `State`.** Como no M7: o teclado, o mouse e a área de transferência falam
  com `self.session`; só `window/panes.rs` e `window/tabs.rs` sabem que há outros painéis. Os outros, visíveis ou não,
  ficam em `parked`; `State::with_pane` troca um painel visível para dentro por um instante (pintar, girar a roda,
  repintar a saída dele). O renderizador desenha para um painel de cada vez (`Renderer::set_pane`).
- **Aba = `Tab::id`.** O que a faixa mostra de cada aba (ponto, sino, ícone, o comando que um split repete) pendura no
  id da aba, que não muda quando painéis entram e saem; o `WM_PTY` carrega o id do painel.
- **Saída de painéis.** Um painel visível sem foco lê o PTY e repinta só as próprias linhas sujas; um painel de aba em
  segundo plano só acende o ponto da aba; os dois descartam escritas na área de transferência (OSC 52).
- **Novo painel** nasce com o comando da aba, na pasta que o shell do painel focado informou (OSC 7/9;9), e já com o
  tamanho final (nenhum pseudo console é redimensionado logo depois de nascer). `--split right=<cmd>|down=<cmd>`
  (repetível, vale para a última `--tab`, ou para a primeira aba) monta a árvore antes de abrir a janela; é uma ajuda
  para scripts e capturas. Sob o Wine o `conhost` não implementa `ResizePseudoConsole` e quebra cedo linhas coloridas em
  consoles estreitos (conta os bytes das sequências de cor como colunas), então nesse modo os painéis nascem com um
  console largo e a janela encolhe a grade na hora.
- **Cores do anel e da divisória** vêm da paleta do tema (`accent`, `border`); nada novo no esquema de cores.
- **Ações novas:** `toggle_zoom_pane` (`alt+shift+z`). `split_vertical` = painel novo à direita, `split_horizontal` =
  painel novo embaixo (os nomes já existiam). Todas têm linha no esquema do `rusty-config`.

## 7. Validar no Windows real (não dá para provar sob Wine)

1. **Snap Layouts:** passar o mouse sobre o botão de maximizar (e `Win+Z`) mostra a grade de layouts; cliques nas
   células encaixam a janela; os glifos continuam corretos depois do encaixe.
2. **DWM com moldura própria:** sombra, contorno de 1 px e cantos arredondados do Windows 11 presentes (restaurada) e
   sem folga nem faixa preta nas bordas ao maximizar (retângulo de `WM_NCCALCSIZE`), em monitores com barra de tarefas
   embaixo, em cima e à esquerda, e com barra de tarefas oculta automaticamente.
3. **Modo escuro do menu do sistema:** o menu de clique direito na faixa segue o tema escuro (`uxtheme` ordinal 135
   `SetPreferredAppMode`, se `DWMWA_USE_IMMERSIVE_DARK_MODE` sozinho não bastar) e o título da janela na barra de
   tarefas/Alt+Tab aparece certo.
4. **Fontes de glifos:** Segoe Fluent Icons (Windows 11), fallback Segoe MDL2 Assets (Windows 10), fallback desenhado
   (instalação sem as duas); alinhamento vertical dos glifos nos 4 DPIs.
5. **Aero Snap e arrasto:** arrastar a faixa encaixa nas bordas; duplo clique maximiza/restaura; arrastar uma janela
   maximizada pela faixa a restaura sob o ponteiro.
6. **DPI misto:** mover entre monitores de 100% e 150%/200% refaz faixa, fonte e padding sem borrar.
7. **Bordas de redimensionar:** os 6 px (mais o preenchimento do sistema) acertam no topo, onde ficam por cima da margem
   de 4 px; cantos funcionam; os botões de legenda no canto superior direito continuam clicáveis.
8. **ClearType:** o texto das abas (fundo `strip`) e do terminal fica nítido; sem franjas de cor sobre o fundo
   misturado do polegar da scrollbar.
9. **Contraste real:** conferir as paletas num monitor de verdade em ambiente claro e escuro (os números acima são
   matemáticos).
10. **Splits (M8):** o `ResizePseudoConsole` de cada painel quando a divisória é arrastada (sob o Wine ele não faz nada);
    o cursor de redimensionar (`IDC_SIZEWE`/`IDC_SIZENS`) sobre a divisória e durante o arrasto; a roda no painel sob o
    ponteiro com o foco em outro; o anel de foco e o toque de acento na divisória nos 4 DPIs (a divisória de 1 px e o anel
    de 2 px viram 1, 1, 2, 2 px e 2, 3, 3, 4 px); `Alt+setas` com um painel só chegando ao programa; a RAM absoluta de
    4 abas x 2 painéis (`scripts/check-ram-splits.sh` sob o Wine; no Windows real, as mesmas opções do `rterm.exe` com o
    `check-ram.ps1`) contra os 25 MB do PLAN.
