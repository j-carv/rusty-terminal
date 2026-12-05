# Mods em Luau do Rusty

Especificação do sistema de mods do Rusty: o que um mod pode fazer, como ele é carregado, executado, limitado e
distribuído. Este documento descreve o **desenho alvo** (API versão 1). Nada disto está implementado ainda; o único
código do ramo `wip/luau-mods` é o cabeçalho do motor, `mods/engine/rusty_luau.h`, que este texto segue.

Os exemplos completos estão em [`docs/mods-examples/`](mods-examples/). Eles são revisados contra esta especificação:
cada função usada aparece aqui, e cada configuração usada em `rusty.settings.get` está declarada no `mod.ini`.

Regra de produto: **todo texto que o mod mostra na tela é em inglês**, como no resto do Rusty. Esta documentação é em
português; os nomes da API e as chaves são em inglês.

---

## 1. Resumo

- Um mod é uma pasta com `mod.ini` (metadados e permissões) e `init.luau` (código). Opcionalmente, outros arquivos
  `.luau` na mesma pasta, carregados com `require`.
- O código roda no **Luau** (dialeto de Lua criado pela Roblox, versão 0.745, usado aqui sem nada da plataforma
  Roblox), dentro de uma VM por mod.
- A VM fica num `rusty-luau.dll` separado, carregado **só quando há algum mod habilitado**. O host dos mods (manifestos, permissões, lojas, eventos) fica no `rusty_mods.dll` (crate `mods-dll/`, fora do `rterm.exe`), carregado pela mesma condição; o `rterm.exe` só troca mensagens com ele (`platform/mods/host.rs`, `loader.rs`).
- O mod recebe **eventos** (abriu uma aba, o comando terminou, a tecla foi pressionada...) e chama a **API** `rusty.*`
  para agir: rodar ações nativas, mexer em abas e painéis, mostrar um segmento na barra de status, colocar um item na
  paleta de comandos, abrir um popup com lista e campo de texto, colorir trechos do texto na tela, guardar dados, ler
  arquivos do projeto, copiar para a área de transferência etc.
- Não há rede, não há acesso ao sistema além do que as permissões declaradas liberam, e cada callback tem um orçamento
  de tempo e cada VM um limite de memória. Um mod que estoura qualquer um dos dois é desativado com uma notificação.

---

## 2. Decisões

As decisões vindas do pedido estão na primeira parte. Na segunda parte estão as decisões tomadas ao escrever esta
especificação, que pedem confirmação. Cada uma aparece também no ponto do texto onde se aplica.

### 2.1 Decisões do pedido

| Tema | Decisão |
| --- | --- |
| Motor | Luau oficial (`vendor/luau`, 0.745) compilado em `rusty-luau.dll`; carregado só com mod habilitado. |
| Host | `rusty_mods.dll` (crate `mods-dll/`): o host em si, carregado só com mod habilitado. Sem ela os mods ficam desligados. |
| Sandbox | Sem `io`, `os`, `debug`, `package`, `load`, `loadstring`, `dofile`, `loadfile`, `getfenv`, `setfenv`. `require` próprio, só para a pasta do mod. |
| Memória | 8 MB por VM (`memory_mb`, padrão 8). Estourou: mod desativado. |
| Tempo | 20 ms por callback (`time_ms`, padrão 20). Estourou: callback abortado e mod desativado, com notificação. |
| Permissões | Declaradas no `mod.ini`: `clipboard`, `fs_read`, `spawn`, `pane_text`. Sem rede, em nenhuma hipótese. |
| Timers | Não existem a menos que o mod chame `rusty.timer.every` ou `rusty.timer.after` (opt-in). |
| Onde ficam | `%APPDATA%\Rusty\mods\<nome>\` com `mod.ini` e `init.luau`. |
| Habilitação | `[mods] enabled = a, b` no `rusty.conf`, e uma seção por mod (`[mods.<nome>]`) para as configurações, editável no `rusty-config`. |
| Recarga | Ao mudar um arquivo da pasta do mod, o mod é recarregado (sem reiniciar o Rusty). |
| Textos | Em inglês, como produto. |

### 2.2 Decisões tomadas nesta especificação

| # | Decisão | Motivo |
| --- | --- | --- |
| D1 | **`fs_read` lê também as pastas de projeto** dos painéis abertos: o cwd de cada painel e os ancestrais até o primeiro diretório com `.git`. Sem `.git`, só o próprio cwd. Além da pasta do mod. | O pedido pede o exemplo "git-branch" lendo `.git/HEAD`, que está fora da pasta do mod. Com escopo só na pasta do mod, o exemplo não existe. **Confirmado pelo usuário em 2026-12-04.** |
| D2 | **`rusty.pane.send_text` exige `spawn`.** | Texto digitado num shell executa comandos. Tratar como "executar" é o sentido mais honesto da permissão. |
| D3 | **`rusty.open_url` só funciona a partir de um gesto do usuário** (item de paleta, item de menu, tecla, clique, ação de overlay). De timer, de evento ou de `spawn` é recusado. | Sem isso, um mod poderia abrir páginas sem o usuário ver. |
| D4 | **As configurações do mod são declaradas no `mod.ini`** (`[setting.<chave>]`), não no código Lua. | O `rusty-config` precisa desenhar a tela de configurações sem rodar Lua. O código declara só o uso. |
| D5 | **Erro de configuração de mod não rejeita o `rusty.conf`.** O valor inválido vira aviso no log e o padrão é usado. | O arquivo principal continua válido; um mod não derruba as configurações do terminal. (O parser do `rusty.conf` rejeita o arquivo inteiro, como hoje.) |
| D6 | **Timers de mod pausam com a janela sem foco ou minimizada**, e disparam uma vez ao voltar. `background = true` no `opts` mantém o timer rodando. | A regra do projeto: nenhum timer com a janela ociosa e sem foco. |
| D7 | **Dados do mod** (`rusty.store`) ficam em `%LOCALAPPDATA%\Rusty\mod-data\<nome>\store.txt` (formato de texto do núcleo, `rusty-store 1`, ver 9.0), não no `%APPDATA%` (que é itinerante). **Log** em `%LOCALAPPDATA%\Rusty\mods.log`. | Dados locais não devem subir no perfil itinerante. |
| D8 | **Recarga com erro mantém a versão anterior rodando** e mostra a mensagem. | O usuário está editando; um erro de sintaxe não deve apagar o mod da tela. |
| D9 | **Um overlay por vez no processo inteiro.** Abrir outro com um já aberto é recusado. | Evita empilhar popups de mods diferentes. |
| D10 | **Todo item de UI de mod leva o nome do mod** (grupo na paleta, título do overlay e da notificação). | Um mod não pode se passar pela interface do próprio Rusty. |
| D11 | **Permissão negada é erro de execução** (`permission 'clipboard' not granted`), não função ausente. | Mensagem clara para quem está depurando. |
| D12 | **Chave de atalho em conflito com `[keys]` é recusada** no `rusty.keys.bind`, com um aviso no log. O `[keys]` do usuário sempre vence. | A configuração explícita do usuário é a fonte da verdade. |

---

## 3. Arquitetura

```
src/core/mods/        puro, sem Win32 e sem unsafe (regra do projeto)
  manifest.rs         lê e valida o mod.ini (incluindo [setting.*])
  perms.rs            conjunto de permissões e a checagem por chamada
  events.rs           fila de eventos por mod, com a regra de descarte
  limits.rs           tabela de limites (seção 10)
  store.rs            formato do store (texto próprio, `rusty-store 1`) e limites
  regex.rs            motor de regex próprio (Pike VM, sem retrocesso)
  scope.rs            regras de escopo de arquivos (sobre caminhos já canônicos)
  value.rs            codificação de valores do ABI (tags 0 a 7)

src/platform/mods/    unsafe permitido, com // SAFETY:
  loader.rs           (rterm.exe) LoadLibraryW/GetProcAddress de rusty_mods.dll e as funções rm_* do ABI dela
  host.rs             (rterm.exe) ponte: envia eventos, recebe pedidos e avisos, guarda o estado mostrado nas configurações
  dll/                (compilado só no rusty_mods.dll, via mods-dll/): host.rs (uma VM por mod, orçamento, lojas), luau.rs (rl_* do
                      rusty-luau.dll), exports.rs (rm_* e a codificação dos pedidos)
  watch.rs            (fase 2) observa a pasta mods\ (reaproveita a thread de recarga)

mods/engine/rusty_luau.h   ABI C do rusty-luau.dll (versão 1; cabeçalho no ramo)
mods/engine/shim.cpp       shim C++ sobre a VM do Luau; test_engine.cpp testa a DLL
vendor/luau/               Luau 0.745 (VENDOR.txt); não é dependência do Cargo
scripts/build-luau.sh      compila vendor/luau + shim em rusty-luau.dll
mods-dll/                  crate rusty_mods.dll: compila src/core e src/platform/mods/dll (host, Luau, exports)
```

- O **núcleo** (`src/core/mods/`) decide tudo que não precisa do sistema: validação, permissões, fila, limites, regex,
  formato do store. Ele é testável no Linux, sem Wine.
- O **DLL** é um binário separado do `rterm.exe`, instalado ao lado dele. O `rterm` faz `LoadLibraryW` só quando
  `[mods] enabled` não está vazio, e confere `rl_abi_version() == 1`. Sem o DLL, os mods habilitados ficam com erro
  e o terminal segue normal.
- O **Luau não é dependência do Cargo**. Ele entra como fonte vendorizada, compilada por um script. a entrada está aprovada em `DEPS.md` (2026-11-02).
- Os valores cruzam a fronteira com a codificação binária do ABI (`mods/engine/rusty_luau.h`): nil, boolean, número
  (f64), string, lista, mapa, e funções como handles inteiros.

---

## 4. Pasta do mod e `mod.ini`

```
%APPDATA%\Rusty\mods\
  git-branch\
    mod.ini
    init.luau
    util.luau        (opcional: require("util"))
```

O nome da pasta é o nome do mod, e tem de ser igual ao campo `name`.

### 4.1 Chaves do `mod.ini`

| Chave | Obrigatória | Padrão | Regra |
| --- | --- | --- | --- |
| `name` | sim | | Texto de 1 a 48 bytes, igual ao nome da pasta. |
| `version` | sim | | Um a três números separados por ponto, como `1.2.0`. |
| `author` | não | vazio | Texto, até 64 bytes. |
| `description` | não | vazio | Texto em inglês, até 200 bytes. |
| `main` | sim | | Caminho relativo dentro da pasta, terminando em `.luau`, sem `..`. |
| `api` | sim | | Inteiro. Precisa ser `1` (seção 11). |
| `permissions` | não | nenhuma | Lista separada por vírgula: `clipboard`, `fs_read`, `spawn`, `pane_text`. |
| `memory_mb` | não | 8 | 1 a 64. |
| `time_ms` | não | 20 | 1 a 200. |

Nesta fase, chave desconhecida, chave repetida e valor inválido são erro, com a linha e a causa; o mod fica com
erro e os outros não são afetados. As únicas seções aceitas são as `[setting.<chave>]` da 4.2; qualquer outra é erro.

### 4.2 Configurações do mod: `[setting.<chave>]`

> Lido pelo host desde a fase 2b (9.0). A tela **Mods** do `rusty-config` ainda não existe: por enquanto os valores
> são escritos à mão em `[mods.<nome>]` no `rusty.conf`.

Cada seção `[setting.<chave>]` declara uma configuração que o usuário pode alterar no `rusty-config`, na categoria
**Mods**. A chave tem o formato `^[a-z][a-z0-9_]{0,31}$`; até 32 configurações por mod.

| Chave | Tipos | Obrigatória | Observação |
| --- | --- | --- | --- |
| `type` | `bool`, `int`, `float`, `text`, `color`, `choice` | sim | |
| `default` | do tipo | sim | Valor usado quando o `rusty.conf` não tem a chave ou tem valor inválido. |
| `min`, `max` | `int`, `float` | não | Faixa inclusiva. Sem `min`/`max`, `int` vai de -2147483648 a 2147483647. |
| `max_length` | `text` | não | Padrão 256 caracteres. |
| `options` | `choice` | sim | De 1 a 16 valores, separados por vírgula. O `default` tem de estar na lista. |
| `label` | todos | sim | Até 40 caracteres. |
| `description` | todos | sim | Até 160 caracteres. |

Exemplo (de `mods-examples/clock/mod.ini`):

```ini
[setting.format]
type = choice
default = 24h
options = 24h, 12h
label = Time format
description = 24-hour or 12-hour clock.
```

Os valores no `rusty.conf` seguem a sintaxe normal do arquivo (texto entre aspas, número, `true`/`false`, `#rrggbb`).

### 4.3 Exemplo mínimo

```ini
name = hello
version = 1.0.0
author = Rusty examples
description = Says hello in the status bar.
main = init.luau
api = 1
permissions =
memory_mb = 8
time_ms = 20
```

```lua
rusty.on("startup", function()
    rusty.ui.status.segment{ id = "hello", text = "hello", color = "muted", align = "left" }
end)
```

---

## 5. Configuração

### 5.1 `rusty.conf`

```ini
[mods]
enabled = git-branch, clock, quick-snippets

[mods.clock]
format = "12h"
show_seconds = false

[mods.git-branch]
position = "left"
```

- `[mods] enabled` é a lista de mods habilitados, na ordem de carga (a ordem vale para os eventos e para as teclas).
  Vazia (o padrão) significa que nenhum mod é carregado e o `rusty-luau.dll` nem é aberto.
- Nome desconhecido na lista: aviso no log; os outros são carregados.
- `[mods.<nome>]`: valores das configurações declaradas no `mod.ini`. Chave desconhecida ou valor inválido: aviso e
  padrão (decisão D5).
- Hoje o parser de `core/config.rs` não conhece `[mods]` nem `[mods.<nome>]` (são seções desconhecidas e geram aviso).
  Isso é uma pendência da seção 16.

### 5.2 `rusty-config`

Uma categoria **Mods** lista os mods instalados (pasta `mods\`), com:

- nome, versão, autor e descrição;
- estado: `enabled`, `disabled`, `error: <motivo>` ou `disabled (after error)`;
- permissões, com `spawn` marcado como aviso (executa programas);
- um interruptor que escreve `[mods] enabled`;
- as configurações declaradas em `[setting.*]`, com os mesmos controles das outras categorias (interruptor, slider, lista
  de opções, editor de cor, texto).

Os temas registrados por mods aparecem no seletor de temas do `rusty-config` a partir de um cache escrito pelo host
na última carga (`%LOCALAPPDATA%\Rusty\mod-data\<nome>\themes.json`), porque o Lua não roda dentro do `rusty-config`.

---

## 6. Ciclo de vida

### 6.1 Carga

Para cada nome em `[mods] enabled`, na ordem:

1. Lê e valida `mod.ini`. Erro: o mod fica com `error`, fim.
2. Cria a VM (`rl_create`) com o limite de memória do mod.
3. Registra a API (todas as funções existem; as que dependem de permissão checam a permissão a cada chamada, decisão D11).
4. Chama `rl_seal`. A partir daqui, a biblioteca padrão e a API ficam somente leitura.
5. Executa `main` com `rl_run` e o orçamento do mod. Erro de compilação ou de execução: o mod fica com `error`.
6. Dispara o evento `startup` para esse mod.

### 6.2 Recarga a quente

- O host observa a pasta `mods\`. Uma alteração em qualquer arquivo de um mod marca o mod para recarga. A recarga espera
  300 ms sem novas alterações (para o salvamento terminar).
- A recarga cria a VM nova e executa o novo `init.luau` (passos 2 a 6 da carga).
- **Se a nova versão compila e roda**: a antiga recebe `shutdown`, é descarregada (timers cancelados, itens de UI
  removidos, store salvo) e a nova entra no lugar.
- **Se a nova versão falha** (erro de sintaxe, `mod.ini` inválido): a versão antiga continua rodando, e a mensagem de
  erro aparece como notificação e no `rusty-config` (decisão D8).
- **Se mudaram as permissões**: o mod é desativado até o usuário reabilitá-lo (no `rusty-config` ou salvando o
  `rusty.conf`). Sem isso, editar o `mod.ini` daria permissões sem aviso.
- A recarga nunca acontece no meio de um callback: a troca é feita na fila de eventos.

### 6.3 Descarregamento

Causas: o mod saiu de `[mods] enabled`, a recarga substituiu a versão, ou o Rusty está fechando.

1. Chama `shutdown` do mod (com orçamento). Se for desativação por erro, não chama, porque a VM pode estar inconsistente.
2. Salva o store (escrita atômica).
3. Remove todos os itens de UI do mod (segmentos, decorações, itens de paleta e de menu, destaques, substituições de
   glifo, overlay, teclas, temas registrados) e cancela timers e assinaturas.
4. Destrói a VM (`rl_destroy`).

Ao fechar o Rusty, `shutdown` roda em ordem inversa à de carga, com um teto de 300 ms no total. Mods que não terminarem
são abandonados.

### 6.4 Desativação

Um mod é desativado (descarregado sem `shutdown`, com a causa no `rusty-config` e uma notificação) quando:

- estoura o orçamento de tempo de um callback (imediato);
- estoura a memória da VM (imediato);
- tem 5 erros de execução em 60 segundos;
- o ABI reporta erro interno (`RL_ERR_INTERNAL`).

Um mod desativado volta a carregar quando a pasta dele muda (salvar um arquivo) ou quando o `rusty.conf` é recarregado.

---

## 7. Modelo de execução

- **Tudo roda na thread da janela.** Callbacks de evento, de timer, de tecla, de paleta, de overlay e de `spawn` são
  executados ali, um de cada vez, na ordem em que entraram na fila.
- **Uma VM por mod.** Nenhum estado é compartilhado entre mods. Um mod não enxerga as variáveis de outro.
- **Orçamento por callback.** Cada chamada de Lua (evento, timer, ação de paleta...) tem seu próprio orçamento de
  `budget_ms`. O motor verifica o relógio em pontos seguros (laços e chamadas). Funções nativas longas não são
  interrompidas no meio: por isso `rusty.spawn` é assíncrono e `rusty.fs.read` tem limite de tamanho.
- **Ordem de eventos.** Os eventos entram numa fila por mod. Eventos do mesmo tipo entregues em sequência; se a fila
  do mod passar de 1000 itens, `output_line` é descartado primeiro, depois `resize` e `cwd_changed` são fundidos
  (fica só o último por painel). `command_*` nunca são descartados.
- **Teclas.** Ordem de processamento de uma tecla pressionada:
  1. handlers `rusty.on("key")`, na ordem de carga; o primeiro que devolve `"consume"` encerra;
  2. `rusty.keys.bind` dos mods (só chords que não estão no `[keys]`);
  3. ações do `[keys]` do usuário;
  4. codificação e envio ao programa do painel.
  Com um overlay de mod aberto, as teclas vão para o overlay, e nada disso acontece.
- **Reentrância.** Uma função `rusty.*` nunca chama Lua de volta na mesma VM. `rusty.action` não executa a ação na hora:
  ela entra numa fila e roda depois do callback atual (fila de 64). As funções de `rusty.tab.*` e `rusty.pane.*` agem na
  hora e devolvem o id do que acabaram de criar (`rusty.tab.open` devolve o número da aba nova).
- **Gestos do usuário.** São gestos: `key`, item de paleta, item de menu de contexto, `on_click` de segmento ou de
  destaque, `bind` de tecla, e evento de overlay. Não são gestos: `startup`, timers, os outros eventos e `on_done` de
  `spawn`. Só os gestos liberam `rusty.open_url` (decisão D3).

---

## 8. Eventos

`rusty.on(event, fn)` registra uma função. `fn` recebe **uma tabela** `ev` com os campos abaixo. Eventos sem campos
recebem uma tabela vazia. Campos marcados com `?` podem ser `nil`. Campos novos podem aparecer em versões futuras; os
mods devem ignorar o que não conhecem.

| Evento | Quando | Campos de `ev` |
| --- | --- | --- |
| `startup` | Depois da carga do mod (e de cada recarga). | nenhum |
| `shutdown` | Ao descarregar ou ao fechar o Rusty. Sem garantia de terminar. | nenhum |
| `tab_opened` | Aba criada. | `tab: number`, `profile: string?`, `cwd: string?` |
| `tab_closed` | Aba fechada. | `tab: number` |
| `tab_focused` | Aba ativa mudou. | `tab: number`, `previous: number?` |
| `pane_opened` | Painel criado (aba ou divisão). | `pane: number`, `tab: number`, `cwd: string?` |
| `pane_closed` | Painel fechado. | `pane: number`, `tab: number` |
| `pane_focused` | Painel com foco mudou. | `pane: number`, `tab: number`, `previous: number?` |
| `resize` | Tamanho do painel em células mudou. Fundido a cada 50 ms por painel. | `pane`, `tab`, `cols: number`, `rows: number` |
| `title_changed` | Título do painel mudou (programa via OSC 0/2, ou mod). | `pane`, `tab`, `title: string` |
| `bell` | BEL recebido. | `pane`, `tab` |
| `cwd_changed` | Diretório atual informado pelo shell (OSC 7 ou OSC 9;9). | `pane`, `tab`, `cwd: string` |
| `command_started` | OSC 133;C: o comando começou. | `pane`, `tab` |
| `command_finished` | OSC 133;D: o comando terminou. | `pane`, `tab`, `exit_code: number?`, `duration_ms: number?` |
| `key` | Tecla pressionada, antes de atalhos e codificação. Ver seção 7. | `key: string`, `ctrl: boolean`, `alt: boolean`, `shift: boolean`, `repeat: boolean`, `text: string?` |
| `selection_changed` | Seleção mudou (ou foi apagada). | `pane`, `tab`, `active: boolean`, `chars: number` |
| `config_reloaded` | `rusty.conf` foi recarregado com sucesso. | nenhum por enquanto (`changed: {string}` é alvo da fase 2) |
| `output_line` | Linha nova de saída de um painel. **Só entregue se o mod assinou.** | `pane`, `tab`, `text: string` (sem cores), `dropped: number` |

Notas:

- `key`: `key` usa os mesmos nomes do `[keys]` (`a`, `1`, `f12`, `up`, `enter`, `escape`, `pageup`, `plus`...). Só
  pressionamentos (com `repeat` para autorrepetição); não há evento de soltar a tecla.
  Devolva `"consume"` para engolir a tecla. Qualquer outro retorno, ou nenhum, deixa seguir.
- `command_finished.duration_ms` é nil quando o `C` não foi visto (prompt vazio). `exit_code` é nil quando o shell não
  informou o código.
- `output_line`: limite de 200 linhas por segundo por mod. O excedente é descartado, e a próxima entrega informa quantas
  linhas foram perdidas em `dropped`. Precisa de assinatura explícita: `rusty.on("output_line", fn)`.
- `config_reloaded` é o único aviso de que uma configuração de mod mudou (`mods.<nome>.<chave>`). Não há evento
  específico para isso.

---

## 9. API

### 9.0 API registrada nesta fase

Esta é a API que o host registra hoje (`src/platform/mods/dll/host.rs`, ABI 2). Os nomes das seções 9.1 a 9.11 que não
aparecem aqui são **fase 2**: descrevem o alvo e não existem no host até serem registrados. Os exemplos usam esses
nomes e dizem isso no topo do `init.luau`.

| Função | Devolve | Notas |
| --- | --- | --- |
| `rusty.on(evento, fn)` | id (número) | Evento desconhecido, ou `output_line` sem `pane_text`: erro. |
| `rusty.off(id)` | boolean | `false` se o id não existe. |
| `rusty.log(texto, nível?)` | nada | Nível `info` (padrão), `warn` ou `error`; outro valor é erro. |
| `rusty.api.version()` | `1` | |
| `rusty.mod.info()` | mapa `name`, `version`, `dir`, `api` | |
| `rusty.store.get(chave)` | texto, número, booleano ou nil | |
| `rusty.store.set(chave, valor)` | boolean | `false` quando a store está cheia (256 chaves ou 64 KB). |
| `rusty.store.delete(chave)` | boolean | |
| `rusty.store.keys()` | lista de textos | |
| `rusty.action(nome)` | boolean | `false` se a fila (64) está cheia. Permissão negada: erro. |
| `rusty.notify(texto)` | boolean | Mostra "nome: texto". Uma por segundo por mod; `false` no excedente. |
| `rusty.pane.send_text(texto, painel?)` | boolean | Sem `painel`, o painel focado. Exige `spawn`. Até 64 KB. |
| `rusty.settings.get(chave)` | boolean, número ou texto | O valor de `[mods.<nome>]` no `rusty.conf`, ou o `default` do `mod.ini`. Chave não declarada: erro. |
| `rusty.api.has(caminho)` | boolean | Se `"rusty.tab.open"` (por exemplo) existe nesta versão. |
| `rusty.time.now()` | mapa | `year`, `month`, `day`, `hour`, `min`, `sec`, `wday` (1 = domingo), `yday`, `unix`. Hora local. |
| `rusty.time.format(fmt, t?)` | texto | Subconjunto do strftime (9.5). Resultado de até 256 bytes. |
| `rusty.os.name()` | `"windows"` | Função, não constante. |
| `rusty.os.home()` | texto | `%USERPROFILE%`. |
| `rusty.os.cwd()` | texto ou nil | Pasta do painel focado (OSC 7 ou 9;9). |
| `rusty.env(nome)` | texto ou nil | Nomes com TOKEN, SECRET, PASSWORD, PASS, KEY, CREDENTIAL ou AUTH devolvem nil. |
| `rusty.path.join(...)`, `basename(c)`, `dirname(c)` | texto | Só texto; não tocam no disco. |
| `rusty.str.width(texto)` | número | Largura em células. |
| `rusty.str.truncate(texto, células, reticências?)` | texto | Corta para caber em `células`. |
| `rusty.tab.open(opts?)` | número da aba | `profile`, `cwd`, `title`. Exige `spawn`. Perfil desconhecido ou falha ao iniciar: erro. |
| `rusty.tab.close(aba)`, `rusty.tab.focus(aba)` | boolean | `false` quando a aba não existe. Fechar a última aba fecha a janela. |
| `rusty.tab.set_title(aba, título?)` | boolean | Fixa o título (até 256 caracteres) até ser limpo com nil. |
| `rusty.tab.list()` | lista de mapas | `id`, `title`, `cwd`, `pane`, `focused`. |
| `rusty.tab.focused()`, `rusty.pane.focused()` | número | |
| `rusty.pane.split(direção, opts?)` | número do painel | `"vertical"` ou `"horizontal"`; `pane`, `profile`, `cwd`. Exige `spawn`. Sem espaço: erro. |
| `rusty.pane.close(painel?)`, `rusty.pane.focus(painel)` | boolean | `false` quando o painel não existe. Focar traz a aba dele para a frente. |
| `rusty.pane.list(aba?)` | lista de números | Sem `aba`, a aba ativa. |
| `rusty.pane.info(painel?)` | mapa ou nil | `id`, `tab`, `cwd`, `title`, `cols`, `rows`, `visible`. |
| `rusty.pane.text(painel?, opts?)` | texto | Tela, mais `lines` linhas de histórico (até 5000). Exige `pane_text`. |
| `rusty.pane.last_output(painel?)` | texto ou nil | Saída do último comando (OSC 133), até 1 MB (o final). Exige `pane_text`. |
| `rusty.pane.selection(painel?)` | texto ou nil | Exige `pane_text`. |
| `rusty.clipboard.get()` | texto ou nil | Exige `clipboard`. |
| `rusty.clipboard.set(texto)` | boolean | Exige `clipboard`. Até 1 MB; acima disso é erro. |
| `rusty.open_url(url)` | boolean | Só a partir de um gesto (handler de `key`, tecla de `keys.bind`, item de paleta; D3); fora dele é erro. Mesmos esquemas do Ctrl+clique. |
| `rusty.search.open(consulta?)` | boolean | Abre a busca do painel focado e preenche a primeira linha de `consulta`. |
| `rusty.timer.after(ms, fn, opts?)` | id (número) | Roda `fn` uma vez depois de `ms` (0 a 86 400 000). `opts.background = true` roda também com a janela sem foco. Até 64 timers por mod. |
| `rusty.timer.every(ms, fn, opts?)` | id (número) | Roda `fn` a cada `ms` (mínimo 250; menos que isso é erro). |
| `rusty.timer.cancel(id)` | boolean | `false` se o timer não existe mais. |
| `rusty.keys.bind(tecla, fn)` | boolean | Sintaxe do `[keys]` (`"ctrl+alt+k"`). Tecla que está no `[keys]` ou em outro mod: erro (D12). Até 32 por mod. `fn` roda como gesto. |
| `rusty.keys.unbind(tecla)` | boolean | `false` se este mod não tinha essa tecla. |
| `rusty.ui.palette.add({ id, title, run })` | boolean | Item na paleta de comandos (`Ctrl+Shift+P`), mostrado como "mod: título". Mesmo `id` substitui. Título até 80 caracteres; até 64 itens por mod. `run` roda como gesto. |
| `rusty.ui.status.segment({ id, text, color?, align?, tooltip?, on_click? })` | boolean | Segmento na barra de status (faixa no rodapé, só existe com ao menos um). `text` uma linha de até 64 células; `color` é um nome do tema ou `#rrggbb`; `align` `"left"` (padrão) ou `"right"`; até 16 por mod. Mesmo `id` substitui e mantém a posição. `on_click` roda como gesto. `tooltip` é aceito e ignorado. |
| `rusty.ui.status.remove(id)` | boolean | `false` se o mod não tem esse segmento. |
| `rusty.ui.tab.decorate(aba, { color?, icon?, badge? })` | boolean | Marca uma aba: `color` (nome do tema ou `#rrggbb`) vira uma faixa na borda de baixo; `icon` (até 2 células) aparece antes do título; `badge` (até 4 células) depois dele. Uma decoração por aba por mod (a nova substitui); com mais de um mod, vale a última. `false` se a aba não existe. |
| `rusty.ui.tab.clear(aba)` | boolean | Tira a decoração deste mod; `false` se não havia. |
| `rusty.fs.read(caminho)` | texto | Exige `fs_read`. Até 256 KB (maior: erro `file too large`); bytes que não são UTF-8 viram U+FFFD. Caminho relativo parte da pasta do painel focado. Fora do escopo (D1, 9.6): erro `outside the allowed folders`. Não existe: erro. |
| `rusty.fs.kind(caminho)` | `"file"`, `"dir"` ou nil | Exige `fs_read`. nil quando não existe ou está fora do escopo. |
| `rusty.fs.find_up(nome, de?)` | caminho ou nil | Exige `fs_read`. Procura `nome` (só nome, sem `\\`, `/`, `:` ou `..`) em `de` (padrão: pasta do painel focado) e nos ancestrais até a pasta com `.git`; sem `.git`, só em `de`. Até 32 níveis. `de` fora do escopo: erro. |
| `rusty.ui.palette.remove(id)` | boolean | `false` se o item não existe. |
| `require(nome)` | valor do módulo | `nome.luau` da pasta do mod. Roda uma vez e fica em cache. Ciclo: erro. |
| `print(...)`, `warn(...)` | nada | Viram `rusty.log` nos níveis `info` e `warn`. |

**Desvios da especificação.** O ABI registra só funções, e cada chamada devolve um valor. Estas são as decisões
do orquestrador de 2026-11-02, que aceitou os desvios:

| Especificado | Como está |
| --- | --- |
| `rusty.on` devolve um objeto `Sub` com `:off()` | Devolve o id; `rusty.off(id)` remove. |
| `rusty.api.version` e `rusty.mod.info` como constante e campos | São funções. Um `rl_set_value` no ABI 2 permitiria valores (P13). |
| `rusty.log.warn(t)` e `rusty.log.error(t)` | `rusty.log(t, "warn")` e `rusty.log(t, "error")`. |
| `rusty.store.set` devolve `true` ou `nil, motivo` | Devolve `true`, ou `false` quando a store está cheia. Valor de tipo errado é erro. |
| Falhas devolvem `nil, "motivo"` (`tab.open`, `pane.split`, `open_url`) | Cada chamada devolve um valor só: a falha é erro Lua, com o motivo na mensagem. Use `pcall` para tratar. |
| `rusty.os.name` é um texto | É função: `rusty.os.name()`. |
| `rusty.timer.*` devolve um objeto `Timer` com `:cancel()` | Devolve o id; `rusty.timer.cancel(id)` cancela. |
| `keywords` em `rusty.ui.palette.add` | Aceito e ignorado: a paleta procura no título. |
| O grupo do item de paleta é o nome do mod | O nome do mod vem no texto do item ("mod: título"). |
| `rusty.search.close()` e `rusty.pane.process_name()` | Ainda não registradas. |
| `rusty.action` com nome desconhecido é erro | Não é erro neste host; quem executa decide (P14). |
| `budget_ms` no `mod.ini` | `time_ms`. (`budget_ms` continua sendo o parâmetro de `rl_run`, no ABI.) |
| Store de 1 MB no total, 16 KB por valor | 64 KB no total; 16 KB por valor é o limite do ABI (P15). |
| `rusty.notify` com 200 caracteres | 512 bytes, somando "nome: ". |
| Dados em `mod-data\<nome>\store.json` (D7) | `store.txt`, na mesma pasta. |
| Erro de execução desativa na hora (pedido inicial) | 5 erros em 60 s desativam (6.4). Decidido pelo orquestrador. |
| Eventos com campos extras (`repeat` e `text` em `key`, `dropped` em `output_line`) | Ficam de fora: o núcleo ainda não carrega esses campos (fase 2). `tab` em `resize`, `title_changed`, `cwd_changed`, `command_*`, `bell` e `selection_changed` já vem (fase 2a). |

#### Fase 2b, primeira parte: perguntas respondidas na hora (ABI 2)

- **Configurações.** As seções `[setting.<chave>]` do `mod.ini` (4.2) são lidas; os valores vêm de `[mods.<nome>]` no
  `rusty.conf`. Valor fora da faixa ou de tipo errado: vale o `default` e o usuário é avisado. Uma mudança no
  `rusty.conf` chega aos mods antes do evento `config_reloaded`.
- **Ponte síncrona.** `rm_call` recebe uma função da janela. As funções de `rusty.tab.*`, `rusty.pane.*`,
  `rusty.clipboard.*`, `rusty.os.cwd`, `rusty.open_url` e `rusty.search.open` perguntam à janela e recebem a resposta
  antes de a chamada Lua voltar (`src/platform/window/mods_api.rs`). A permissão é conferida no host antes da pergunta.
- **Sem reentrada.** Enquanto um handler roda, o host fica emprestado para a chamada. Os eventos que as respostas
  provocam (a aba que o mod abriu, o foco que mudou) esperam o handler terminar e são entregues em seguida, na ordem.
- **Valor de um mod.ini sem aspas** pode ser uma cor (`default = #e8743b`); comentário no fim da linha precisa de um
  espaço antes do `#` ou do `;`.

#### Fase 2b, segunda parte: timers, teclas e paleta

- **Timers.** Só existem se o mod pedir. O host guarda a hora de cada um; a janela arma **um** timer do Windows
  (`TIMER_MODS`) para o mais próximo, e nenhum quando não há timer de mod. Com a janela sem foco ou minimizada só
  contam os timers com `background = true`: os outros esperam e rodam uma vez quando a janela volta (D6). Um timer
  repetido que atrasou não roda em rajada: o próximo disparo é contado a partir do último.
- **Teclas de mod.** Depois dos handlers de `key` e antes do `[keys]` (seção 7). A janela guarda quem ligou cada
  tecla; uma tecla de um mod que parou volta a ficar livre na primeira vez que é apertada.
- **Paleta.** Os itens dos mods entram na paleta de comandos entre os perfis e as ações.
- **Gesto.** Função de tecla ligada e de item de paleta rodam como gesto: `rusty.open_url` funciona dentro delas.

#### Fase 2a: o que a janela faz com os mods

Ligado em `[mods] enabled` (lista de nomes de pasta, separados por vírgula; padrão vazio). Sem mod habilitado nada
carrega: sem `rusty-luau.dll`, sem thread de observação, sem evento.

- **Eventos disparados** (`src/platform/window/mods.rs` e os ganchos em `tabs.rs`, `panes.rs`, `shellint.rs`,
  `reload.rs`, `window.rs`): `startup` (pelo host), `tab_opened`, `tab_closed`, `tab_focused`, `pane_opened`,
  `pane_closed`, `pane_focused`, `resize` (uma vez por painel que mudou de tamanho numa passagem de layout; sem
  fusão de 50 ms), `title_changed`, `bell`, `cwd_changed` (OSC 7 e 9;9), `command_started` e `command_finished` (OSC 133),
  `key` (antes de atalhos e da codificação; `consume` engole a tecla), `selection_changed`, `config_reloaded`.
  Evento sem assinante não custa nada (`Subscriptions::listens`). `shutdown` roda ao sair (o `Drop` do host).
- **Pedidos executados** (os que o host produz hoje): `rusty.action(nome)` pela tabela real de ações
  (`config::parse_action`; nome desconhecido é recusado com aviso), `rusty.pane.send_text(texto, painel)` para o painel
  focado ou para um painel em segundo plano, e `rusty.notify(texto)`.
- **Aviso ao usuário.** `rusty.notify` mostra um toast: uma linha ("mod: texto", só a primeira linha do texto, até 80
  células) num quadro no canto inferior direito do painel em frente, por 3 a 8 segundos (mais tempo para texto mais
  longo); um aviso novo substitui o anterior. O timer do toast é de um disparo só e existe apenas enquanto o toast está
  na tela. Além disso, `rusty.notify` e os avisos do host (mod desativado, dados danificados) fazem a barra de tarefas
  piscar enquanto a janela não está em primeiro plano, e escrevem uma linha em stderr. Toda recusa vai para stderr. O host também grava `%LOCALAPPDATA%\Rusty\mods.log`.
- **Recarga.** Uma alteração em `[mods] enabled` reinicia os mods. Uma alteração numa pasta de mod (ou na pasta
  `mods\`) reinicia todos depois de 150 ms de silêncio. A observação usa uma thread por pasta, não recursiva, porque a
  observação recursiva (`bWatchSubtree`) não avisa de arquivos em subpastas sob Wine. Reiniciar = `shutdown` dos
  antigos, descarregar, carregar os novos. A recarga ainda derruba a versão antiga mesmo se a nova falhar (o 6.2
  pede o contrário; fica para a fase 2b).
- **Depuração.** `RTERM_MODS_LOG=1` imprime uma linha por evento entregue, por pedido executado e por recusa. Os
  testes em `tests/mods_window.rs` leem essas linhas.
- **Barra de status.** Aparece sob os painéis só enquanto algum mod tem segmento; o corpo da janela encolhe a altura de uma linha de texto. Cada lado cresce da sua borda, na ordem de inclusão; o que não cabe não é mostrado. Um segmento cuja função de clique falha é removido.
- **Arquivos.** O escopo de `fs_read` é calculado a cada chamada: a pasta do mod e a pasta de projeto de cada painel aberto naquele momento (ou só os arquivos direto na pasta do painel, fora de um projeto; ver 9.6). O caminho é canonicalizado (links e junções resolvidos) antes do teste, então um link não leva para fora.
- **Ainda falta.** Overlays, `rusty.spawn`, temas, destaques,
  `output_line` (não é disparado), fusão de `resize`, e as opções de `rusty.notify` (`title`, `level`, `pane`).

### 9.1 Convenções

- **Erros de programação** (tipo errado, nome de ação desconhecido, configuração não declarada, permissão não concedida)
  geram **erro Lua**. O erro cai no log e conta para a desativação (seção 6.4).
- **Condições de execução** (arquivo não existe, painel fechado, store cheio) devolvem `nil, "motivo"` ou `false`.
- **IDs** de aba e de painel são inteiros positivos, estáveis durante a sessão do Rusty e nunca reaproveitados.
- **Cores** são tokens (`text`, `muted`, `accent`, `success`, `warning`, `error`) ou `"#rrggbb"`. Os tokens seguem o tema
  ativo, então um mod não precisa conhecer as cores de cada tema.
- **Tipos** usados abaixo:

```lua
type Color   = string      -- "text" | "muted" | "accent" | "success" | "warning" | "error" | "#rrggbb"
type Style   = { fg: Color?, bg: Color?, underline: boolean?, bold: boolean? }
type Sub     = number                                          -- rusty.on devolve o id; rusty.off(id) remove (fase 2: objeto com :off())
type Timer   = { cancel: (self: Timer) -> () }                -- rusty.timer.*
type Regex   = { find: (self: Regex, text: string, init: number?) -> (number?, number?, ...string?),
                 gmatch: (self: Regex, text: string) -> () -> (number?, number?, ...string?) }
type Overlay = { set: (self: Overlay, root: Widget) -> boolean, close: (self: Overlay) -> () }
type Widget  = table       -- criado por rusty.ui.Text, Row, Column, List, Input, Progress, Spacer
```

### 9.2 Núcleo

Registrado nesta fase:

```lua
rusty.mod.info() -> { name, version, dir, api }    -- função; ver 9.0
rusty.api.version() -> 1                            -- função

rusty.on(event: string, fn: (ev: table) -> any?) -> number
-- Devolve o id da assinatura. Evento desconhecido, ou output_line sem pane_text: erro.
-- Limite: 256 assinaturas por mod.

rusty.off(id: number) -> boolean

rusty.action(name: string) -> boolean
-- Enfileira uma ação nativa (apêndice A). false quando a fila (64) está cheia.
-- Ação que exige permissão não concedida (spawn, clipboard): erro.
-- Nome desconhecido não é erro neste host; quem executa decide (P14).

rusty.notify(text: string) -> boolean
-- Mostra "nome-do-mod: texto" na barra de status. Até 512 bytes no total.
-- No máximo 1 por segundo por mod: o excedente devolve false.

rusty.log(text: string, level: "info" | "warn" | "error"?)
-- Escreve "nome [nível] texto" em %LOCALAPPDATA%\Rusty\mods.log. Nível desconhecido: erro.
-- Passa de 100 linhas por segundo por mod: o excedente é descartado sem aviso.
-- Não há rusty.log.warn nem rusty.log.error (seção 9.0).
```

Fase 2 (ainda não registrado):

```lua
rusty.mod.name, rusty.mod.version, rusty.mod.dir, rusty.mod.api   -- campos; hoje: rusty.mod.info()
rusty.version       : string    -- versão do Rusty
rusty.notify(text, opts: { title, level, pane }?)                  -- opções
```

### 9.3 Abas e painéis

> Registrado, menos `rusty.pane.process_name`; ver os desvios em 9.0 (falha é erro Lua).

```lua
rusty.tab.open(opts: { profile: string?, cwd: string?, title: string? }?) -> number | (nil, string)
-- profile: nome de um [profile.<nome>] do rusty.conf. Nome desconhecido: erro.
rusty.tab.close(tab: number) -> boolean
rusty.tab.focus(tab: number) -> boolean
rusty.tab.set_title(tab: number, title: string?) -> boolean
-- Título fixado pelo mod: substitui o título do programa (OSC 0/2) até ser limpo com nil.
rusty.tab.list() -> { { id: number, title: string, cwd: string?, pane: number, focused: boolean } }
rusty.tab.focused() -> number?

rusty.pane.split(direction: "vertical" | "horizontal", opts: { pane: number?, profile: string?, cwd: string? }?) -> number | (nil, string)
-- "vertical" = lado a lado (split_vertical); "horizontal" = um sobre o outro (split_horizontal).
rusty.pane.close(pane: number?) -> boolean
rusty.pane.focus(pane: number) -> boolean
rusty.pane.focused() -> number?
rusty.pane.list(tab: number?) -> { number }

rusty.pane.info(pane: number?) -> { id: number, tab: number, cwd: string?, title: string,
                                    cols: number, rows: number, visible: boolean }?
-- pane nil = painel focado. `visible`: a aba do painel é a ativa e a janela não está minimizada.
-- nil quando o painel não existe (mais).

rusty.pane.process_name(pane: number?) -> string?
-- Nome do executável filho do shell que está na frente, sem caminho ("git.exe"). nil quando
-- o próprio shell está na frente ou quando não dá para saber. Custa cerca de 1 ms (uma
-- captura de processos): chame em eventos, nunca em um laço.
```

### 9.4 Texto e seleção dos painéis

> Registrado; ver 9.0.

```lua
rusty.pane.text(pane: number?, opts: { lines: number? }?) -> string
-- Tela visível, com `lines` linhas do histórico acima (até 5000). Linhas separadas por "\n",
-- espaços do fim de cada linha removidos. Sem cores.

rusty.pane.last_output(pane: number?) -> string?
-- Saída do último comando terminado (marcas OSC 133: do C ao D). Até 1 MB (o final).
-- nil sem comando terminado ou com saída vazia.

rusty.pane.selection(pane: number?) -> string?
-- Texto selecionado no painel, ou nil.

rusty.pane.send_text(text: string, pane: number?) -> boolean
-- Digita `text` no painel, como se o usuário tivesse digitado (UTF-8). "\n" vira Enter ("\r").
-- Sem colagem entre marcadores (bracketed paste). Até 64 KB por chamada.
-- Exige a permissão `spawn` (decisão D2).
```

Ler texto de painel (`pane.text`, `last_output`, `selection`) e assinar `output_line` exigem a permissão
`pane_text` (decisão P7). Sem ela, a chamada é erro de execução (decisão D11) e a assinatura é recusada.

### 9.5 Ambiente: hora, sistema e variáveis

> Registrado; `rusty.os.name` é função (9.0).

```lua
rusty.time.now() -> { year: number, month: number, day: number, hour: number, min: number,
                      sec: number, wday: number, yday: number, unix: number }
-- Hora local. wday: 1 = domingo.

rusty.time.format(fmt: string, t: table?) -> string
-- Formatação estilo strftime, com este subconjunto: %Y %y %m %d %H %I %M %S %p %a %A %b %B %j %%.
-- Sem `t`, usa a hora atual.

rusty.os.name : string      -- "windows"
rusty.os.home() -> string   -- %USERPROFILE%
rusty.os.cwd() -> string?   -- diretório do painel focado (OSC 7/9;9); nil se desconhecido

rusty.env(name: string) -> string?
-- Variável de ambiente do processo do Rusty (não do shell de um painel). Nomes que contêm
-- TOKEN, SECRET, PASSWORD, PASS, KEY, CREDENTIAL ou AUTH (sem diferenciar maiúsculas) devolvem
-- nil, sem consultar o sistema.
```

### 9.6 Arquivos, caminhos e `require`

> **Registrado** (9.0), com uma diferença: as falhas de `rusty.fs.read` são erros Lua (use `pcall`), não `nil, motivo`.

Permissão `fs_read`. Escopo (decisão D1):

- a pasta do mod (`rusty.mod.dir`), e
- para cada painel aberto: a pasta do projeto dele, isto é, o cwd e os ancestrais até o primeiro diretório que contém
  `.git` (inclusive), com tudo o que está abaixo dela. Sem `.git`, só os arquivos que estão direto no cwd, sem as
  subpastas: um shell parado na pasta do usuário não abre a pasta do usuário inteira. Um projeto cuja raiz é a raiz de
  um disco ou a própria pasta do usuário (um repositório de dotfiles, por exemplo) conta como sem `.git`.

O host canonicaliza o caminho (resolve `..`, prefixos `\\?\` e junções/links simbólicos) **antes** de testar o escopo.
Fora do escopo: `nil, "outside the allowed folders"`.

```lua
rusty.fs.read(path: string) -> string | (nil, string)
-- Bytes do arquivo (sem decodificar). Até 256 KB; maior: nil, "file too large".

rusty.fs.kind(path: string) -> "file" | "dir" | nil
-- nil quando não existe ou está fora do escopo.

rusty.fs.find_up(name: string, from: string?) -> string?
-- Procura `name` (arquivo ou pasta) em `from` (padrão: cwd do painel focado) e sobe os
-- ancestrais até o primeiro diretório com `.git`, inclusive. Até 32 níveis. Devolve o caminho
-- encontrado ou nil. Sem `.git`, procura só em `from`.
```

Sem listagem de diretórios e sem escrita.

```lua
rusty.path.join(...: string) -> string     -- com o separador do Windows, sem permissão
rusty.path.basename(path: string) -> string
rusty.path.dirname(path: string) -> string
```

`require("nome")` carrega `nome.luau` da pasta do mod (sem subpastas fora dela, sem `..`), uma vez por VM, e devolve o
valor que o módulo retorna. Não há `require` de bibliotecas do sistema.

### 9.7 Processos

> **Fase 2.** Ainda não registrado nesta fase; ver 9.0.

Permissão `spawn`.

```lua
rusty.spawn(program: string, args: { string }, opts: {
    cwd: string?, timeout_ms: number?, on_done: (result: SpawnResult) -> ()
}) -> boolean | (nil, string)

type SpawnResult = { code: number?, stdout: string, stderr: string, timed_out: boolean, error: string? }
```

- `program` é um nome procurado no `PATH` ou um caminho absoluto. **Sem shell**: nada de `cmd /c`.
- Roda numa thread própria; `on_done` é chamado na thread da janela, como um callback comum (sem gesto do usuário).
- `timeout_ms` padrão 5000, máximo 30000; ao estourar, o processo é encerrado e `timed_out = true`.
- Stdin fechado. Saída de cada fluxo limitada a 256 KB.
- Até 4 processos ao mesmo tempo por mod.
- O processo filho **não** é sandbox. Ele tem os privilégios do usuário e pode usar a rede. Por isso `spawn` aparece
  em destaque no `rusty-config` (seção 12).

### 9.8 Área de transferência, links e busca

> Registrado, menos `rusty.search.close`; `open_url` só num handler de `key` e a falha é erro Lua (9.0).

```lua
rusty.clipboard.get() -> string?          -- Permissão: clipboard. Texto Unicode; nil se vazio ou não textual.
rusty.clipboard.set(text: string) -> boolean  -- Permissão: clipboard. Até 1 MB.

rusty.open_url(url: string) -> boolean | (nil, string)
-- Abre http://, https://, file:// ou mailto: no programa padrão, com a mesma lista de
-- esquemas do Ctrl+clique. Só a partir de um gesto do usuário (decisão D3). Outro esquema: erro.

rusty.search.open(query: string?) -> boolean
-- Abre a busca do painel focado e preenche a consulta (texto simples).
rusty.search.close() -> boolean
```

Colar é `rusty.action("paste")`, que não exige permissão.

### 9.9 Interface

> **Registrado** (9.0), menos `tooltip`, que é aceito e ignorado.

#### Barra de status

Faixa fina no rodapé da janela. Só aparece quando há ao menos um segmento. Lado esquerdo e direito; dentro de cada lado,
a ordem de inclusão.

```lua
rusty.ui.status.segment(opts: {
    id: string, text: string, color: Color?, align: "left" | "right"?,
    tooltip: string?, on_click: (() -> ())?
}) -> boolean
-- Cria ou atualiza. `text`: até 64 células. `align` padrão "left". `on_click` roda como gesto.

rusty.ui.status.remove(id: string) -> boolean
```

#### Abas

```lua
rusty.ui.tab.decorate(tab: number, opts: { color: Color?, icon: string?, badge: string? }) -> boolean
-- color: faixa na borda da aba. icon: até 2 células. badge: até 4 células, à direita do título.
-- Uma decoração por aba por mod (a nova substitui a anterior).
rusty.ui.tab.clear(tab: number) -> boolean
```

#### Paleta de comandos

```lua
rusty.ui.palette.add(opts: { id: string, title: string, keywords: string?, run: () -> () }) -> boolean
rusty.ui.palette.remove(id: string) -> boolean
-- O grupo mostrado é sempre o nome do mod. `title` até 80 caracteres. Até 64 itens por mod.
```

Pendência P2: a paleta ainda não existe como ação nativa neste ramo.

#### Menu de contexto

```lua
rusty.ui.context_menu.add(opts: {
    id: string, title: string, when: "always" | "selection" | "link"?, run: (ctx: { pane: number, text: string? }) -> ()
}) -> boolean
rusty.ui.context_menu.remove(id: string) -> boolean
-- when "selection": só com texto selecionado. "link": só com link sob o ponteiro.
-- ctx.text: a seleção (ou o link). Até 16 itens por mod.
```

#### Destaques por expressão regular

```lua
rusty.ui.highlight.add(opts: {
    id: string, pattern: string, style: Style, on_click: ((text: string, pane: number) -> ())?
}) -> boolean
rusty.ui.highlight.remove(id: string) -> boolean
-- Pinta as ocorrências nas linhas visíveis de todos os painéis. A busca é por linha lógica
-- (linhas quebradas pelo tamanho da janela são unidas), então um link quebrado ainda é achado.
-- on_click só roda quando não há link nativo (OSC 8 ou URL) sob o ponteiro.
-- Até 16 destaques por mod; 1000 ocorrências por destaque por quadro. Sintaxe: apêndice B.
```

#### Glifos

```lua
rusty.ui.glyph.replace(opts: { from: number, to: number?, text: string }) -> boolean
rusty.ui.glyph.restore(from: number) -> boolean
-- Só troca o desenho. Cópia, busca e seleção continuam com o caractere original.
-- `from` e `to` são pontos de código (inclusive, até 256 de intervalo).
-- `text` ocupa as células do glifo original: 1 célula para um caractere de 1 célula
-- (texto maior é cortado), 2 para um de 2 células.
```

#### Overlay (popup) e widgets

```lua
rusty.ui.overlay.open(opts: {
    id: string?, title: string, width: number?, height: number?,
    root: Widget, on_event: ((ev: OverlayEvent) -> ())?
}) -> Overlay | (nil, string)
-- Um overlay por vez no processo (decisão D9). width/height em células: padrão 60 x 20;
-- faixa 20 a 120 e 5 a 50. O título mostra o nome do mod ("git-branch · Title").
-- Esc fecha. Tab e Shift+Tab mudam o foco entre List e Input. Setas movem a lista; Enter
-- ativa. Clique ativa ou foca.

type OverlayEvent = {
    type: "activate" | "highlight" | "change" | "submit" | "close",
    id: string?, value: string?, reason: ("user" | "mod")?
}
-- activate:  List, Enter ou clique. id = id da lista, value = id do item.
-- highlight: a seleção da List mudou. value = id do item.
-- change:    Input mudou (a cada tecla). value = texto.
-- submit:    Enter num Input. value = texto.
-- close:     fechado pelo usuário (Esc, clique fora) ou pelo mod. reason diz qual.

Overlay:set(root: Widget) -> boolean
-- Troca a árvore. Widgets com o mesmo `id` mantêm foco e texto digitado.
Overlay:close()
```

Widgets (criados com `rusty.ui.<Nome>{ ... }`; a árvore tem até 500 nós; uma lista tem até 1000 itens):

```lua
rusty.ui.Text{ text: string, style: ("normal" | "muted" | "accent" | "bold" | "error")?,
               align: ("left" | "center" | "right")?, wrap: boolean? }
-- Sem `wrap`, o texto que não cabe é cortado com reticências.

rusty.ui.Row{ children: { Widget }, gap: number? }        -- horizontal, gap em células (padrão 0)
rusty.ui.Column{ children: { Widget }, gap: number? }     -- vertical

rusty.ui.List{ id: string, items: { { id: string, label: string, detail: string? } },
               height: number?, filter: boolean?, selected: number? }
-- Eventos: highlight, activate. `filter = true` digita para filtrar a lista na hora.

rusty.ui.Input{ id: string, value: string?, placeholder: string?, width: number? }
-- Eventos: change, submit.

rusty.ui.Progress{ id: string?, value: number, label: string? }   -- value entre 0 e 1 (fixado nas bordas)

rusty.ui.Spacer{ size: number? }                          -- espaço flexível; padrão 1 célula
```

### 9.10 Configuração, temas e teclas

> **Fase 2**, menos `rusty.settings.get`, que já está registrado (9.0).

```lua
rusty.config.get(key: string) -> boolean | number | string
-- Leitura de qualquer chave do rusty.conf, exceto [keys] e [profile.*]. Chave inexistente: erro
-- (ajuda a pegar erro de digitação). Cores vêm como "#rrggbb". Só leitura.

rusty.settings.get(key: string) -> boolean | number | string
-- Valor de uma configuração declarada em [setting.<chave>] do mod. Não declarada: erro.

rusty.theme.register(name: string, colors: {
    background: Color, foreground: Color, cursor: Color, selection: Color,
    palette: { Color }     -- exatamente 16 cores, ANSI 0 a 15
}) -> boolean
-- Nome: ^[a-z0-9][a-z0-9-]{0,31}$, sem colidir com temas nativos. Até 8 temas por mod.
-- Enquanto o mod está habilitado, o nome vale em [colors] theme. Sem o mod, o tema volta ao
-- padrão com um aviso.

rusty.theme.set(name: string) -> boolean
-- Troca o tema da sessão (sem gravar no rusty.conf). Some quando o rusty.conf é recarregado
-- ou o mod sai. Nome desconhecido: false.
rusty.theme.current() -> string

rusty.keys.bind(chord: string, fn: () -> ()) -> boolean | (nil, string)
-- Chord com a sintaxe do [keys] ("ctrl+alt+k"). fn roda como gesto. Recusado se o chord já
-- está no [keys] (decisão D12) ou em outro mod. Até 32 por mod.
rusty.keys.unbind(chord: string) -> boolean
```

### 9.11 Dados, temporizadores, regex e texto

> **Fase 2.** Ainda não registrado nesta fase; ver 9.0.

```lua
rusty.store.get(key: string) -> Value?
rusty.store.set(key: string, value: Value) -> boolean | (nil, string)
rusty.store.delete(key: string) -> boolean
rusty.store.keys() -> { string }
type Value = string | number | boolean | { [string]: Value } | { Value }
-- Dados persistentes do mod (ver limites na seção 10). Os valores são JSON:
-- números finitos, sem funções, sem ciclos, profundidade até 8. Escrita com 500 ms de atraso
-- e salva atomicamente; o Rusty salva de novo ao fechar. Só o próprio mod acessa.

rusty.timer.every(ms: number, fn: () -> (), opts: { background: boolean? }?) -> Timer
rusty.timer.after(ms: number, fn: () -> (), opts: { background: boolean? }?) -> Timer
-- every: mínimo 250 ms. after: de 0 a 86400000 ms. Pausam com a janela sem foco ou minimizada
-- e disparam uma vez ao voltar (decisão D6). background = true mantém o timer rodando.
-- Timer:cancel(). Até 64 por mod.

rusty.regex.compile(pattern: string, opts: { ignore_case: boolean? }?) -> Regex | (nil, string)
-- Sintaxe no apêndice B. Padrão de até 512 bytes; até 4096 estados.
-- find(text, init): devolve início e fim (inclusive, em bytes, base 1) e as capturas, ou nil.
-- gmatch(text): iterador com as mesmas devoluções, uma por ocorrência.

rusty.str.width(text: string) -> number          -- largura em células (caracteres largos contam 2)
rusty.str.truncate(text: string, cells: number, ellipsis: string?) -> string
-- Corta para caber em `cells` células; se cortou, o reticências (que conta no limite) é colocado no fim.
```

Bibliotecas padrão do Luau que **não** tocam o sistema estão disponíveis: `math`, `string` (padrões do Lua, não regex),
`table`, `utf8`, `bit32`, `buffer` e `coroutine`. `task` (do Roblox) não existe: use timers.

---

## 10. Limites

| Item | Padrão | Máximo ou regra |
| --- | --- | --- |
| Memória por VM | 8 MB (`memory_mb`) | 1 a 64 MB; estouro desativa o mod |
| Tempo por callback | 20 ms (`time_ms`) | 1 a 200 ms; estouro desativa o mod |
| Erros de execução | 5 em 60 s desativam | |
| Código (`init.luau` e cada `require`) | | 256 KB por arquivo |
| Assinaturas de evento | | 256 por mod |
| Fila de eventos por mod | | 1000 itens; `output_line` e depois `resize`/`cwd_changed` são descartados ou fundidos |
| `output_line` | | 200 linhas por segundo por mod |
| Ações na fila (`rusty.action`) | | 64 |
| Notificações | | 1 por segundo por mod; 512 bytes com o nome do mod |
| Log (`rusty.log`) | | 100 linhas por segundo por mod |
| Timers | | 64 por mod; `every` ≥ 250 ms |
| Segmentos de status | | 16 por mod; 64 células de texto |
| Decorações de aba | | 1 por aba por mod; ícone até 2 células; badge até 4 |
| Itens de paleta | | 64 por mod; título até 80 caracteres |
| Itens de menu de contexto | | 16 por mod |
| Destaques | | 16 por mod; 1000 ocorrências por destaque e quadro |
| Substituições de glifo | | 64 por mod; intervalo até 256 |
| Atalhos (`rusty.keys.bind`) | | 32 por mod |
| Temas registrados | | 8 por mod; exatamente 16 cores de palette |
| Configurações do mod | | 32 `[setting.*]` |
| Overlay | | 1 no processo; 20x5 a 120x50 células; 500 widgets; 1000 itens por lista |
| Store | | 256 chaves; chave até 64 bytes; valor até 16 KB (ABI); total 64 KB nesta fase (P15) |
| `rusty.fs.read` | | 256 KB por chamada |
| `rusty.fs.find_up` | | 32 níveis |
| Área de transferência | | 1 MB por leitura ou escrita |
| `rusty.pane.send_text` | | 64 KB por chamada |
| `rusty.pane.last_output` | | 1 MB (o final da saída) |
| `rusty.pane.text` | | 5000 linhas de histórico |
| `rusty.spawn` | 5 s de tempo | 30 s; 4 processos ao mesmo tempo; 256 KB de saída por fluxo |
| Regex | | padrão até 512 bytes; 4096 estados; sem retrocesso (tempo linear) |
| Valor codificado (ABI) | | 16 KB; profundidade 8 |

---

## 11. Versionamento e compatibilidade

- O campo `api` do `mod.ini` declara a versão da API em que o mod foi escrito. Hoje só existe a **1**. Um mod com
  `api` maior que a suportada pelo Rusty é desativado com a mensagem "requires api N; this Rusty supports up to M".
- **Dentro da mesma versão de API**, o Rusty só acrescenta: funções novas, campos novos em eventos, widgets e opções
  novas. Um mod escrito para a 1 continua funcionando em qualquer versão do Rusty que suporte a 1.
- Para checar recursos: `rusty.api.has("ui.overlay")`. A lista de recursos é publicada junto com a versão.
- **Mudança que quebra** (renomear, mudar o sentido de um campo, remover função) só vem com um novo número de `api`.
  O Rusty continua carregando a versão anterior da API por pelo menos uma versão de produto, com aviso no log.
- Campos de eventos: mods devem ignorar campos desconhecidos.
- **ABI do motor** (`rl_*`): tem versão própria (`RL_ABI_VERSION`, hoje 1). Qualquer mudança incrementa o número, e o
  host recusa um DLL com outra versão.
- **Versão do Luau** (`rl_luau_version`, hoje 0.745) só muda em versão de produto, com teste da suíte de mods de
  exemplo.

---

## 12. Segurança

### 12.1 Modelo

Um mod é **código que o usuário instalou**. O sistema não tenta impedir que um mod malicioso faça o que um programa
instalado faria; ele tenta:

1. impedir que um mod com erro trave ou consuma o terminal (orçamento de tempo e de memória, desativação automática);
2. dar acesso a recursos do sistema só pelas permissões declaradas e checadas a cada chamada;
3. impedir a saída de dados pela rede (a API não tem rede; `spawn` pode usar a rede, e por isso é destacado);
4. impedir que o mod engane o usuário sobre quem está falando (todo item de UI leva o nome do mod).

### 12.2 Camadas

- **Isolamento**: uma VM por mod; nenhum estado compartilhado.
- **Sandbox**: bibliotecas perigosas removidas (seção 2.1); `require` restrito à pasta do mod; `load`/`loadstring`
  ausentes, então não há código gerado em tempo de execução.
- **Limites**: memória por VM, tempo por callback, tamanho de todas as entradas e saídas (seção 10).
- **Permissões**: declaradas no `mod.ini`, conferidas no host a cada chamada. Mudança de permissão exige nova
  habilitação (seção 6.2).
- **Escopo de arquivos**: caminho canonicalizado antes do teste; sem listagem e sem escrita; leitura limitada.
- **Área de transferência**: leitura e escrita só com `clipboard`.
- **Execução**: `spawn` sem shell, com tempo máximo, saída limitada e aviso no `rusty-config`.
- **Links**: `rusty.open_url` só por gesto do usuário e só com os esquemas do Ctrl+clique.
- **Variáveis de ambiente**: nomes que parecem segredos devolvem nil (seção 9.5).
- **Interface**: overlay com o nome do mod no título; `Esc` sempre fecha; grupo da paleta é o nome do mod.
- **Dados**: store de cada mod em pasta própria; nenhum mod lê o store de outro.

### 12.3 O que não é protegido (e por quê)

- **`spawn` é execução arbitrária**: um mod com `spawn` pode rodar qualquer programa com os privilégios do usuário, e
  esses programas podem usar a rede. A permissão é a declaração disso, e o `rusty-config` mostra o aviso. Não instale
  mods com `spawn` de fontes em que você não confia.
- **Leitura do texto dos painéis exige `pane_text`** (decisão P7). Mesmo com a permissão, um mod pode ler tudo que
  aparece nos painéis, inclusive senhas que apareçam na tela. A permissão é a declaração disso, e o `rusty-config`
  mostra o aviso. Confiança é a mesma exigida para instalar um programa.
- **Não há assinatura de mods.** Instalar um mod é copiar uma pasta. Confie na origem.
- **Um mod pode mentir sobre si mesmo** (`description`, `author`); o nome na UI é o nome da pasta.

---

## 13. O que mods não podem fazer

- Acessar rede (nem sockets, nem HTTP, nem DNS). `spawn` é a única saída, e ela é visível.
- Usar `io`, `os`, `debug`, `package`, `load`, `loadstring`, `dofile`, `loadfile`, `getfenv`, `setfenv`.
- Carregar DLL, executar código nativo ou chamar a Win32 diretamente.
- Ler arquivos fora da pasta do mod e dos projetos dos painéis abertos; listar diretórios; escrever em arquivo.
- Ler ou alterar o `rusty.conf`, o código do Rusty ou a pasta de outro mod (ou o store de outro mod).
- Mexer nos bytes que o programa do painel recebe ou envia. Eles podem ser lidos (`output_line`, `pane.text`) e
  enviados (`send_text`, com `spawn`), mas o fluxo do ConPTY não é interceptado.
- Pintar pixels, usar fontes, desenhar fora das áreas da API (nada de framebuffer, nada de GPU).
- Ocultar ou substituir elementos nativos da interface: só acrescentar segmentos, decorações, itens e overlays.
- Criar atalhos globais (fora da janela) ou atalhos que o `[keys]` do usuário já usa.
- Ter timers sem pedir. Timers existem só por chamada explícita, e pausam com a janela ociosa, a menos que o mod
  peça `background = true` (fora do padrão, e marcado no `rusty-config`).
- Abrir URL sem gesto do usuário.
- Ter threads próprias ou corrotinas que sobrevivam ao callback. Corrotinas são permitidas dentro de um callback, e o
  orçamento cobre todas elas.
- Gravar mais que os limites do store, ou ler valores que não sejam JSON simples.

---

## 14. Testando mods

- **`rusty mod check <pasta>`** (planejado): valida o `mod.ini` e compila o `init.luau` com o parser do Luau, sem
  rodar. É o que foi usado para checar os exemplos deste repositório.
- **`rusty mod run <pasta> --events <arquivo.json>`** (opcional, fase 2): roda o mod numa VM sem janela, alimentando
  eventos gravados em JSON, e imprime as chamadas de API, o tempo gasto por callback e a memória. Serve para testes de
  regressão.
- **Testes do repositório**: `src/core/mods/` tem testes unitários para manifesto, permissões, regex, escopo e store, e
  rodam no gate do Linux. `tests/mods_host.rs` (host com o DLL real) e `tests/mods_examples.rs` (exemplos) rodam sob
  Wine, como o restante da janela.
- **Antes de publicar um mod**: teste com `rusty.config.get` e `rusty.settings.get` nos valores de borda das
  configurações; teste a recarga salvando o arquivo; confira o log em `mods.log`.

---

## 15. Exemplos

Cada pasta em [`docs/mods-examples/`](mods-examples/) tem `mod.ini` e `init.luau`. Para instalar um, copie a pasta para
`%APPDATA%\Rusty\mods\` e adicione o nome em `[mods] enabled`.

| Exemplo | O que mostra | Permissões | APIs principais |
| --- | --- | --- | --- |
| [`git-branch`](mods-examples/git-branch/) | Segmento com a branch do git da aba focada (lê `.git/HEAD`). Duas configurações. | `fs_read` | `fs.find_up`, `fs.kind`, `fs.read`, `pane.info`, `ui.status.segment`, eventos de foco e de cwd |
| [`clock`](mods-examples/clock/) | Relógio na barra de status com timer explícito. Duas configurações. | nenhuma | `time.now`, `time.format`, `timer.every`, `config_reloaded` |
| [`copy-last-output`](mods-examples/copy-last-output/) | Item de paleta que copia a última saída sem linhas vazias nas bordas. | `clipboard` | `ui.palette.add`, `pane.last_output`, `clipboard.set`, `notify` |
| [`auto-tab-title`](mods-examples/auto-tab-title/) | Título da aba: nome do programa enquanto roda, nome da pasta quando ocioso. | nenhuma | `pane.process_name`, `tab.set_title`, `timer.after`, `str.truncate`, `path.basename` |
| [`url-highlight`](mods-examples/url-highlight/) | Sublinha links na tela e tem item para abrir o último link da saída. | nenhuma | `regex.compile`, `ui.highlight.add`, `open_url`, `pane.last_output` |
| [`theme-by-time`](mods-examples/theme-by-time/) | Troca o tema de dia e de noite pela hora local. Quatro configurações. | nenhuma | `theme.set`, `time.now`, `timer.every`, `config_reloaded` |
| [`quick-snippets`](mods-examples/quick-snippets/) | Popup com campo de texto e lista filtrável; Enter digita o trecho no painel. | `spawn` | `ui.overlay.open`, `Input`, `List`, `overlay:set`, `pane.send_text`, `keys.bind` |
| [`command-duration`](mods-examples/command-duration/) | Distintivo na aba quando um comando longo termina em segundo plano, e notificação com a duração. | nenhuma | `command_finished`, `ui.tab.decorate`, `ui.tab.clear`, `notify`, `pane.info.visible` |
| [`kitchen-sink`](mods-examples/kitchen-sink/) | Um exemplo de cada área: configurações de todos os tipos, store, tecla, tecla que engole, tema, menu, destaque, glifo, overlay com Row/Column/Progress/Spacer/List/Input, paleta. | `clipboard` | quase toda a API |

Nenhum exemplo roda por inteiro ainda: cada um usa alguma função que falta e diz qual na nota "Needs phase 2" no topo
do `init.luau`. `tests/mods_examples.rs` confere que cada nome usado está registrado ou anotado, que todos os `mod.ini`
(com as suas `[setting.*]`) são válidos e que todos os `init.luau` compilam.

Para a configuração completa de um exemplo, veja os comentários do `init.luau`. Os valores de `[mods.<nome>]` usados
pelos exemplos são os das seções `[setting.*]` dos `mod.ini`.

---

## 16. Pendências e perguntas em aberto

Itens que dependem de decisão ou de trabalho fora deste documento.

- **P1. Dependência Luau (`DEPS.md`).** Resolvido em 2026-11-02: linha do Luau 0.745 aprovada em `DEPS.md`, a pedido do
  usuário. Falta decidir o tamanho aceitável do DLL (o gate de tamanho cobre só o `rterm.exe`).
- **P2. Paleta de comandos.** Não existe como ação nativa neste ramo (`config.rs` não tem `command_palette`), e a tecla
  que a abre não está decidida. A API `ui.palette.*` depende dela.
- **P3. Barra de status e overlay.** Não existem na janela. Precisam de render próprio (GDI), e a barra de status precisa
  de regra de altura e de quando aparece.
- **P4. Configuração.** `core/config.rs` e o `core/settings/schema.rs` do `rusty-config` precisam aceitar `[mods]` e
  `[mods.<nome>]`, e o `tests/settings_sync.rs` precisa ser ajustado para não reclamar delas.
- **P5. Processo em primeiro plano.** `rusty.pane.process_name` precisa de captura de processos (Toolhelp32) com
  bindings escritos à mão em `src/sys/`. É uma API nova do Win32, com `// SAFETY:`.
- **P6. Escopo de `fs_read` (decisão D1).** Resolvido: confirmado pelo usuário em 2026-12-04 e implementado (9.6).
- **P7. Leitura do texto dos painéis.** Decidido: exige a permissão `pane_text` (núcleo: `Permission::PaneText`,
  `EventKind::missing`). Confirmar.
- **P8. Abrir URL sem gesto (decisão D3).** Confirmar a restrição.
- **P9. Fontes da especificação.** Pedido mencionava um parágrafo "Luau mods" e as regras em `docs/HANDOFF.md`, e um
  `docs/KEYS.md`. No ramo `wip/luau-mods` o `HANDOFF.md` não tem esse parágrafo, e o `KEYS.md` não existe (existe no ramo
  `wip/win32-input-mode`). A referência de teclas usada aqui é a seção `[keys]` do `config.example.ini`, e as regras de
  trabalho vêm do `CLAUDE.md`.
- **P10. Worktrees do Git.** Em worktrees e submódulos, `.git` é um arquivo com o caminho do repositório real, que fica
  fora do escopo de leitura. Os exemplos mostram "worktree" nesse caso. Aceitável ou não?
- **P11. Cache de temas do `rusty-config`.** A lista de temas de mods vem do cache escrito na última carga. Confirmar.
- **P12. Ordem das teclas.** A ordem da seção 7 (mod antes do usuário, para `key`) é uma escolha. Confirmar.

- **P13. ABI 2: valores constantes.** O ABI 1 só registra funções, por isso `rusty.api.version()` e
  `rusty.mod.info()` são funções. Um `rl_set_value` no ABI 2 permitiria `rusty.api.version` e campos como
  `rusty.mod.name`. Mudança de ABI: incrementa `RL_ABI_VERSION` (seção 11).
- **P14. Nome de ação desconhecido.** O host não confere `rusty.action(nome)` contra o apêndice A; isso fica para quem
  executa a ação (a janela, na fase 2). Decidir se a conferência passa a ser do host, com erro Lua.
- **P15. Tamanho da store.** A especificação diz 1 MB no total; o código tem 64 KB (`MAX_BYTES`). Confirmar o valor
  antes da fase 2, porque mudar o limite muda o formato que os mods já gravaram.

---

## Apêndice A. Ações nativas para `rusty.action(name)`

Os nomes são os valores aceitos em `[keys]` (`config.example.ini`):

- Abas: `new_tab`, `close_tab`, `next_tab`, `prev_tab`, `move_tab_left`, `move_tab_right`, `select_tab_1` a `select_tab_9`,
  `new_tab_profile_1` a `new_tab_profile_9`.
- Painéis: `close_pane`, `split_vertical`, `split_horizontal`, `focus_up`, `focus_down`, `focus_left`, `focus_right`,
  `resize_up`, `resize_down`, `resize_left`, `resize_right`, `toggle_zoom_pane`.
- Área de transferência: `copy`, `paste`, `copy_last_output`, `select_last_output`.
- Rolagem: `scroll_page_up`, `scroll_page_down`, `scroll_to_top`, `scroll_to_bottom`, `scroll_to_prev_prompt`,
  `scroll_to_next_prompt`.
- Busca e configurações: `search`, `open_settings`.
- Fonte: `font_increase`, `font_decrease`, `font_reset`.

Total: 51 nomes. Não há ações com argumentos: para abrir aba com perfil ou pasta use `rusty.tab.open`, e para dividir com
perfil ou pasta use `rusty.pane.split`.

## Apêndice B. Sintaxe de regex (`rusty.regex`)

Motor próprio, sem retrocesso (tempo proporcional ao tamanho do texto). Sintaxe:

- Caracteres literais; `.` casa qualquer caractere (um ponto de código UTF-8) exceto quebra de linha.
- Classes `[abc]`, intervalos `[a-z]`, negação `[^...]`. Dentro de classe: `\]`, `\\`, `\-` escapam; `-` no fim é literal.
- Escapes: `\d \D \w \W \s \S`; qualquer pontuação escapada (`\.`, `\(`, `\*`) é literal.
- Quantificadores: `*`, `+`, `?`, `{m}`, `{m,}`, `{m,n}`. Sem versões preguiçosas.
- Grupos: `( ... )` capturam; `(?: ... )` não capturam; alternação com `|` (escrita à parte, para não quebrar tabelas).
- Âncoras: `^` e `$` no início e no fim da linha lógica.
- Não existe: referência para trás (`\1`), lookahead ou lookbehind, classes Unicode (`\p{..}`), grupos nomeados.
- `ignore_case` (opção de `compile`) torna a comparação insensível a maiúsculas em ASCII.

Exemplos usados nos exemplos: `https?://[A-Za-z0-9._~:/?#@!$&'*+,;=%-]*[A-Za-z0-9_/#=%-]` (url-highlight) e
`TODO` seguido de `FIXME` em alternação (kitchen-sink).

## Apêndice C. Codificação e ABI

- Valores cruzam o ABI na codificação binária de `mods/engine/rusty_luau.h`: `0` nil, `1` false, `2` true,
  `3` número (f64 little-endian), `4` string (u32 + bytes), `5` lista (u32 + valores), `6` mapa (u32 + pares string/valor),
  `7` função (u32, handle).
- Funções do host são registradas por caminho com `rl_register` (por exemplo `rusty.status.set`), antes de `rl_seal`.
  Nesta fase só há funções; por isso `rusty.api.version` e `rusty.mod.info` são funções (P13).
  O `require` do motor pede a fonte do módulo ao host (`RL_HOST_REQUIRE`).
- Limite de memória e orçamento de tempo entram em `rl_config.memory_limit` e no parâmetro `budget_ms` de `rl_run` e
  `rl_call`. Estouro devolve `RL_ERR_MEMORY` ou `RL_ERR_BUDGET`, que disparam a desativação (seção 6.4).
- Códigos: `RL_OK`, `RL_ERR_RUNTIME` (erro de execução; conta para a desativação), `RL_ERR_COMPILE` (erro de sintaxe),
  `RL_ERR_BUDGET`, `RL_ERR_MEMORY`, `RL_ERR_USAGE` (uso incorreto do ABI, bug do host), `RL_ERR_INTERNAL` (exceção C++
  escapou; desativa o mod).
