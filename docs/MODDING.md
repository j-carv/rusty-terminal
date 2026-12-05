**Português** · [English](MODDING.en.md)

<div align="center">

# Mods em Luau para o Rusty

**Guia de início**: escreva, teste e compartilhe um mod em uma tarde.

[Primeiro mod](#2-seu-primeiro-mod-em-5-minutos) · [mod.ini](#3-referência-do-modini) · [Eventos](#4-ciclo-de-vida-e-eventos) · [API](#5-cheat-sheet-da-api) · [Luau](#6-luau-para-quem-vem-de-outra-linguagem) · [Segurança](#7-permissões-limites-e-segurança) · [Problemas](#8-depuração-e-solução-de-problemas) · [Receitas](#9-receitas-e-exemplos) · [Roadmap](#10-roadmap-e-como-pedir-uma-função) · [Compartilhar](#11-compartilhando-um-mod)

</div>

> [!IMPORTANT]
> **Estado desta versão.** O motor (Luau 0.745 em `rusty-luau.dll`), o host de mods e a API desta página já estão
> no código e são testados sob Wine. Eles já estão ligados à janela: `[mods] enabled` no `rusty.conf`, o envio de
> eventos, a execução dos pedidos dos mods e a recarga a quente funcionam. Falta a parte de interface (barra de
> status, popups, paleta) e algumas funções, marcadas `phase 2b`. As colunas **Status** dizem o que já é verdade.

| Status | Significado |
| --- | --- |
| `works today` | Está no host desta versão, ligado à janela e coberto por testes. |
| `phase 2b` | Planejado. Ainda não existe no código. |

> [!NOTE]
> A referência técnica completa (o contrato, com todas as decisões e pendências) está em
> [docs/MODS.md](MODS.md), em português. Esta página é o caminho para quem só quer escrever um mod.

---

## 1. O que são mods

Um **mod** é uma pasta com dois arquivos (e, opcionalmente, mais arquivos `.luau`) que o Rusty executa quando
acontece algo: abriu uma aba, um comando terminou, uma tecla foi pressionada. O mod responde chamando a **API**
`rusty.*`: escrever no log, guardar dados, pedir uma ação nativa, mostrar uma notificação, digitar texto num painel.

```text
%APPDATA%\Rusty\mods\
  hello\
    mod.ini        metadados e permissões
    init.luau      o código, carregado primeiro
    helpers.luau   opcional: require("helpers")
```

### O que um mod pode fazer

- **Reagir a eventos**: abrir e fechar abas, trocar o foco, o diretório atual de um painel, o fim de um comando,
  o tamanho de um painel, teclas, a seleção, a mudança de título.
- **Guardar dados** entre sessões (`rusty.store`), num arquivo próprio do mod.
- **Pedir ações nativas** do Rusty (`rusty.action("new_tab")`, `split_vertical`, `search`...).
- **Mostrar notificações** (`rusty.notify`) e **escrever um log** próprio (`rusty.log`).
- **Digitar texto num painel** (`rusty.pane.send_text`), com a permissão `spawn`.

### O que um mod não pode fazer

- **Acessar a rede.** Não há sockets, HTTP nem DNS. Um mod não consegue enviar nada para fora.
- **Usar as bibliotecas perigosas do Lua**: `io`, `os`, `debug`, `package`, `load`, `loadstring`, `dofile`, `loadfile`.
  Não existem ou estão vazias (seção [6.4](#64-sandbox-o-que-falta-e-o-que-require-faz)).
- **Ler ou escrever arquivos** fora da pasta do mod. Leitura de arquivos de projeto (`fs_read`) ainda não existe (fase 2b).
- **Mexer nos bytes que um programa recebe ou envia** num painel, nem interceptar o ConPTY.
- **Desenhar pixels**, criar janelas nativas ou esconder elementos da interface do Rusty.
- **Rodar sem pedir**. Não há timers a menos que o mod crie um (`rusty.timer.*`, fase 2b). Mesmo assim, a regra do
  projeto é que nenhum timer roda com a janela ociosa e sem foco.

> [!WARNING]
> **Um mod é código que você instalou.** As limitações acima impedem erros comuns e abusos, mas não substituem a
> confiança na origem. Um mod com `spawn` pode rodar programas com os seus privilégios, e esses programas podem usar
> a rede. Veja a [seção 7](#7-permissões-limites-e-segurança) antes de instalar algo de terceiros.

---

## 2. Seu primeiro mod em 5 minutos

Este mod escreve uma linha no log quando você abre uma aba, conta as abas (o número sobrevive a um reinício) e
mostra uma notificação a cada dez abas. O código está pronto em
[`docs/mods-template/hello/`](mods-template/hello/). Copie os dois arquivos dele e siga os passos.

### Passo 1. Crie a pasta do mod

Abra `%APPDATA%\Rusty\mods\` (cole o caminho na barra de endereços do Explorador). Se a pasta não existir, crie-a.
Dentro dela, crie `hello\`. **O nome da pasta é o nome do mod**, e ele tem de ser igual ao campo `name` do
`mod.ini`.

### Passo 2. Copie os dois arquivos

Copie [`docs/mods-template/hello/mod.ini`](mods-template/hello/mod.ini) e
[`docs/mods-template/hello/init.luau`](mods-template/hello/init.luau) para `%APPDATA%\Rusty\mods\hello\`. O
`mod.ini` é este:

```ini
name = hello
version = 1.0.0
author = Rusty docs
description = Logs each new tab, counts them, and notifies every tenth one.
main = init.luau
api = 1
```

E o `init.luau` começa assim (o arquivo completo, com comentários, está no template):

```lua
local info = rusty.mod.info()
rusty.log("loaded " .. info.name .. " " .. info.version .. ", api " .. rusty.api.version())

rusty.on("tab_opened", function(ev)
    local count = (rusty.store.get("tabs") or 0) + 1
    rusty.store.set("tabs", count)
    rusty.log("tab " .. ev.tab .. " opened, " .. count .. " in total")

    if count % 10 == 0 then
        rusty.notify(count .. " tabs opened so far")
    end
end)
```

### Passo 3. Habilite o mod no `rusty.conf`

Abra o `rusty.conf` (`%APPDATA%\Rusty\rusty.conf`; o `rusty-config` também edita esse arquivo) e acrescente:

```ini
# rusty.conf
[mods]
enabled = hello
```

Vários mods: `enabled = hello, clock, quick-snippets`. A ordem da lista é a ordem em que os mods recebem os eventos.

### Passo 4. Veja o resultado

Abra uma aba nova. Abra o log do Rusty:

```text
%LOCALAPPDATA%\Rusty\mods.log
```

Você deve ver linhas como estas (o formato é `nome [nível] texto`):

```text
hello [info] loaded hello 1.0.0, api 1
hello [info] startup: 0 tabs counted so far
hello [info] tab 1 opened, 1 in total
```

Abra mais nove abas: na décima, o Rusty mostra "hello: 10 tabs opened so far". A contagem fica em
`%LOCALAPPDATA%\Rusty\mod-data\hello\store.txt`, então um reinício continua de onde parou.

> [!NOTE]
> Na janela, a notificação é um aviso na barra de tarefas (o Rusty não tem popup de notificação) e uma linha em
> stderr. A linha do log aparece sempre.

### Passo 5. Edite e veja a recarga

Abra `init.luau` no seu editor, troque `"loaded "` por `"hi, "` e salve. Com o Rusty aberto, o mod é recarregado e a
próxima linha de log já usa o texto novo. A regra que a recarga segue (decisão D8 da [referência técnica](MODS.md)) é
que um erro de sintaxe **mantém a versão anterior rodando** e mostra a mensagem.

> [!NOTE]
> A recarga a quente funciona na janela, que observa a pasta do mod. Mudanças em subpastas (como `lib\`) não
> disparam a recarga: salve o `init.luau`.

### Passo 6. Teste sem janela

Dá para testar um mod sem abrir o terminal: `tests/mods_host.rs` carrega mods de uma pasta temporária com o motor real
(`rusty-luau.dll`), dispara eventos e confere o que o host registrou. Esse é o caminho para o seu próprio mod, e é o
que `scripts/verify.sh` (ou `.\verify.ps1` no Windows) roda no gate.

---

## 3. Referência do `mod.ini`

O `mod.ini` diz quem é o mod, qual é o arquivo principal, de que versão da API ele precisa e o que ele pode fazer.
A sintaxe é a do `rusty.conf`: `chave = valor`, comentários com `#` ou `;` no início da linha, e valores em texto
simples ou entre aspas (`"..."`). **Um valor sem texto nenhum (`chave =`) é erro.** Para deixar vazio, omita a linha
ou escreva `chave = ""`.

| Chave | Obrigatória | Padrão | Regra |
| --- | --- | --- | --- |
| `name` | sim | | 1 a 48 bytes, igual ao nome da pasta. Recomendado: minúsculas, dígitos e hífen. |
| `version` | sim | | de um a três números separados por ponto, como `1.2.0`. |
| `author` | não | vazio | até 64 bytes. |
| `description` | não | vazio | até 200 bytes. Evite `#` e `;` (eles começam um comentário). |
| `main` | sim | | caminho relativo à pasta, terminando em `.luau`, com `/` e sem `..`. Quase sempre `init.luau`. |
| `api` | sim | | precisa ser `1`. Um valor maior é erro (ver [seção 11](#11-compartilhando-um-mod)). |
| `permissions` | não | nenhuma | lista separada por vírgula: `clipboard`, `fs_read`, `spawn`, `pane_text`. |
| `memory_mb` | não | `8` | de 1 a 64: memória máxima da VM do mod. |
| `time_ms` | não | `20` | de 1 a 200: tempo máximo de **cada** chamada ao seu código. |

Exemplo completo, com as chaves opcionais escritas:

```ini
name = git-watch
version = 0.3.1
author = Ana
description = Shows the git branch in the log when a folder changes.
main = init.luau
api = 1
permissions = fs_read, spawn
memory_mb = 8
time_ms = 20
```

### Permissões

| Permissão | Libera hoje | Libera na fase 2b | Notas |
| --- | --- | --- | --- |
| `clipboard` | ações `copy`, `copy_last_output` e `paste` (`rusty.action`); `rusty.clipboard.get` e `set` | nada ainda | uma só permissão cobre leitura e escrita. |
| `fs_read` | nada ainda | `rusty.fs.*` e `rusty.open_url` para links `file:` | sem `fs_read`, a função falha quando for chamada. |
| `spawn` | `rusty.pane.send_text`, `rusty.tab.open`, `rusty.pane.split`; ações `new_tab*`, `split_*` | `rusty.spawn` | digitar num shell executa comandos. Tratado como "executar". |
| `pane_text` | `rusty.pane.text`, `last_output`, `selection` | evento `output_line` | o mod passa a ler o que aparece nos painéis. |

Uma permissão que falta é um **erro de execução** com o nome dela, por exemplo `permission 'spawn' was not granted`.
A checagem é feita a cada chamada, então o mod não ganha uma permissão por ter sido escrito com ela.

### Configurações do mod (`[setting.<chave>]`)

Cada seção `[setting.<chave>]` declara uma configuração do mod. Funciona hoje: o host lê as seções, e o mod lê o
valor com `rusty.settings.get(chave)`. A seção Mods no `rusty-config` (a tela) ainda é fase 2b; por enquanto o
usuário muda o valor em `[mods.<nome>]` no `rusty.conf`.

```ini
[setting.format]
type = choice
default = 24h
options = 24h, 12h
label = Time format
description = 24-hour or 12-hour clock.
```

- Tipos: `bool`, `int`, `float`, `text`, `color` e `choice`. Cada seção precisa de `label`, `description`, `type` e
  `default`. `int` e `float` aceitam `min` e `max`; `text` aceita `max_length`; `choice` exige `options`, e o
  `default` tem de estar na lista.
- Os valores vêm de `[mods.<nome>]` no `rusty.conf`. Valor fora da faixa ou de tipo errado: vale o `default` e o
  usuário é avisado. Uma chave não declarada em `rusty.settings.get` é erro Lua.
- No `mod.ini`, um valor sem aspas pode ser uma cor (`default = #e8743b`). Um comentário no fim da linha precisa de
  um espaço antes do `#` ou do `;`.

### Erros de `mod.ini`: o que você vê

Um `mod.ini` com erro desativa só aquele mod. Os outros continuam. O erro vai para o log, com a linha e o motivo.
Cada bloco abaixo é um arquivo completo, com um único erro. A primeira linha diz o erro que o Rusty mostra.

**Chave com nome errado:**

```ini
# expect-error: unknown key `nmae`
name = hello
nmae = hello
version = 1.0.0
main = init.luau
api = 1
```

No log:

```text
hello [host] disabled: mod.ini line 3: unknown key `nmae`
```

**Chave obrigatória faltando:**

```ini
# expect-error: missing required key `api`
name = hello
version = 1.0.0
main = init.luau
```

No log:

```text
hello [host] disabled: mod.ini: missing required key `api`
```

**Permissão desconhecida:**

```ini
# expect-error: unknown permission `spawnn`
name = hello
version = 1.0.0
main = init.luau
api = 1
permissions = clipboard, spawnn
```

**Valor vazio** (é o erro mais comum ao copiar a especificação antiga):

```ini
# expect-error: missing value
name = hello
version = 1.0.0
main = init.luau
api = 1
permissions =
```

**Limite fora da faixa:**

```ini
# expect-error: `time_ms` must be from 1 to 200
name = hello
version = 1.0.0
main = init.luau
api = 1
time_ms = 500
```

**Versão de API que este Rusty não conhece:**

```ini
# expect-error: unsupported api 2
name = hello
version = 1.0.0
main = init.luau
api = 2
```

**Seção que não é `[setting.<chave>]`:**

```ini
# expect-error: the only sections of mod.ini are [setting.<key>]
name = hello
version = 1.0.0
main = init.luau
api = 1

[format]
type = choice
```

> [!TIP]
> Quando há vários erros no mesmo arquivo, o log mostra todos, separados por `;`. Um mod também é desativado se a
> pasta não bater com `name`: o log diz `mod.ini says other, but the folder is hello`, com os nomes reais.

---

## 4. Ciclo de vida e eventos

### 4.1 Do arquivo à execução

1. **Lê e valida o `mod.ini`.** Erro: o mod fica desativado com a linha e o motivo.
2. **Cria uma VM própria** para o mod, com o limite de `memory_mb`.
3. **Registra a API** e **trava** a biblioteca padrão e a API. A partir daí, um mod não pode trocar `rusty.log` por outra coisa.
4. **Executa `main`** (o `init.luau`) com o limite de `time_ms`. Qualquer erro aqui desativa o mod na hora.
5. **Dispara `startup`.** É o momento de ler o store e de se inscrever em eventos.

Um mod é **uma VM**. Ele não enxerga variáveis de outro mod.

### 4.2 Como um evento chega

`rusty.on(event, fn)` registra uma função, e ela recebe **uma tabela** `ev` com os campos da tabela abaixo. Um campo
que não existe é `nil`. Ignore campos que você não conhece: versões futuras podem acrescentar campos.

```lua
rusty.on("command_finished", function(ev)
    if ev.exit_code ~= nil and ev.exit_code ~= 0 then
        rusty.log("failed in pane " .. ev.pane, "warn")
    end
end)
```

Um handler de `key` pode **engolir** a tecla: devolva a string `"consume"`. Qualquer outro retorno deixa a tecla
seguir.

### 4.3 Eventos e campos

Os campos são os que o host manda **nesta versão**. As notas dizem o que chega depois.

| Evento | Quando dispara | Campos em `ev` | Status | Notas |
| --- | --- | --- | --- | --- |
| `startup` | depois da carga e de cada recarga | nenhum | `works today` | |
| `shutdown` | ao descarregar o mod ou ao fechar o Rusty | nenhum | `works today` | sem garantia de terminar |
| `tab_opened` | uma aba é criada | `tab: number` | `works today` | `profile`, `cwd`: phase 2b |
| `tab_closed` | uma aba é fechada | `tab: number` | `works today` | |
| `tab_focused` | a aba ativa muda | `tab: number` | `works today` | `previous`: phase 2b |
| `pane_opened` | um painel é criado (aba ou divisão) | `pane: number`, `tab: number` | `works today` | `cwd`: phase 2b |
| `pane_closed` | um painel é fechado | `pane: number`, `tab: number` | `works today` | |
| `pane_focused` | o painel com foco muda | `pane: number`, `tab: number` | `works today` | |
| `resize` | o tamanho do painel em células muda | `pane: number`, `cols: number`, `rows: number` | `works today` | `tab`: phase 2b |
| `title_changed` | o título do painel muda (OSC 0 ou 2) | `pane: number`, `title: string` | `works today` | |
| `bell` | o programa emite BEL | `pane: number` | `works today` | |
| `cwd_changed` | o shell informa o diretório (OSC 7 ou 9;9) | `pane: number`, `cwd: string` | `works today` | |
| `command_started` | o comando começou (OSC 133;C) | `pane: number` | `works today` | |
| `command_finished` | o comando terminou (OSC 133;D) | `pane: number`, `duration_ms: number`, `exit_code: number` (ausente se o shell não informou) | `works today` | `tab`: phase 2b |
| `key` | uma tecla foi pressionada, antes dos atalhos | `pane: number`, `key: string`, `ctrl`, `alt`, `shift: boolean` | `works today` | `repeat`, `text`: phase 2b; `consume` engole |
| `selection_changed` | a seleção começou ou terminou | `pane: number`, `active: boolean` | `works today` | `chars`: phase 2b |
| `config_reloaded` | o `rusty.conf` foi recarregado | nenhum | `works today` | `changed`: phase 2b |
| `output_line` | uma linha nova de saída de um painel | `pane`, `text` | `phase 2b` | precisa de `pane_text`; ainda não é entregue |

> [!NOTE]
> **Nomes das teclas** em `key` são os de `[keys]` do `rusty.conf`: `a`, `1`, `f12`, `up`, `enter`, `escape`,
> `pageup`, `plus`... Só há pressionamento: não existe evento de soltar a tecla.

### 4.4 Quando o mod sai

| Causa | O que acontece |
| --- | --- |
| Você tirou o nome de `[mods] enabled` | `shutdown` roda, o store é salvo, a VM é destruída. |
| Você salvou um arquivo do mod (recarga) | a versão nova é carregada; se ela falhar, a anterior continua. |
| Você fechou o Rusty | `shutdown` de cada mod, em ordem inversa à carga, e o store é salvo. |
| O mod estourou um limite (ver [seção 7](#7-permissões-limites-e-segurança)) | desativado, **sem** `shutdown` (a VM pode estar inconsistente); aparece no log. |

---

## 5. Cheat sheet da API

Tudo que está aqui é **a API que o host desta versão registra**, mais o que está planejado. Os nomes são exatos; os
tipos estão na [referência técnica](MODS.md) (seção 9). Quando uma função não existe, usá-la é um erro de execução: por
exemplo `attempt to index nil with 'open'` (para `rusty.tab.open`) ou `attempt to call a nil value`.

> [!IMPORTANT]
> Só as funções marcadas `works today` existem hoje. As outras estão listadas para que você saiba o que vem, e
> chamá-las falha. Um mod escrito para a `api = 1` continua funcionando quando elas chegarem.
>
> Cada chamada devolve **um** valor. Onde a especificação diz `nil, "motivo"` (`tab.open`, `pane.split`,
> `open_url`), a falha é um erro Lua com o motivo na mensagem: use `pcall` para tratar. As funções de abas e painéis
> agem na hora e devolvem o resultado (por exemplo, o número da aba nova). Os eventos que elas provocam
> (`tab_opened`, `pane_focused`...) chegam depois que o handler atual termina.
>
> `rusty.status.set` aparece no apêndice C da especificação, como exemplo do ABI interno do motor. Não é função da API.

### 5.1 Núcleo

| Função | O que faz | Status | Notas |
| --- | --- | --- | --- |
| `rusty.on(event, fn)` | inscreve `fn` num evento; devolve o id da inscrição | `works today` | evento desconhecido ou permissão faltando: erro. Até 256 por mod. |
| `rusty.off(id)` | remove a inscrição | `works today` | `false` se o id não existe |
| `rusty.log(text, level?)` | escreve no `mods.log`; nível `info` (padrão), `warn` ou `error` | `works today` | outro nível é erro. Até 100 linhas por segundo. `rusty.log.warn` e `rusty.log.error` não existem: use o segundo argumento. |
| `print(...)`, `warn(...)` | o mesmo que `rusty.log` com nível `info` e `warn` | `works today` | são globais do Luau |
| `require(name)` | carrega `name.luau` da pasta do mod, uma vez | `works today` | sem `..`, sem caminho absoluto. Ver [6.4](#64-sandbox-o-que-falta-e-o-que-require-faz). |
| `rusty.api.version()` | versão da API (`1`) | `works today` | |
| `rusty.mod.info()` | tabela com `name`, `version`, `dir` e `api` | `works today` | |
| `rusty.mod.name`, `rusty.mod.version`, `rusty.mod.dir`, `rusty.mod.api` | campos diretos, sem parênteses | `phase 2b` | hoje use `rusty.mod.info()` |
| `rusty.version` | versão do Rusty, como texto | `phase 2b` | |
| `rusty.api.has(path)` | diz se um recurso existe nesta versão, por exemplo `rusty.api.has("rusty.tab.open")` | `works today` | devolve boolean |

### 5.2 Store (dados do mod)

| Função | O que faz | Status | Notas |
| --- | --- | --- | --- |
| `rusty.store.get(key)` | lê um texto, número, booleano ou `nil` | `works today` | |
| `rusty.store.set(key, value)` | grava; `true`, ou `false` quando cheio | `works today` | valores: texto, número ou booleano. **Tabelas ainda não** (erro). Até 256 chaves, 64 KB no total, chave até 64 bytes (chave inválida é erro). |
| `rusty.store.delete(key)` | apaga; `true` se apagou | `works today` | |
| `rusty.store.keys()` | lista de chaves | `works today` | |

Os dados ficam em `%LOCALAPPDATA%\Rusty\mod-data\<nome>\store.txt`, em texto. São salvos quando o mod descarrega e,
na janela, ao final de cada rodada de eventos.

### 5.3 Ações, notificações e painéis

| Função | O que faz | Status | Notas |
| --- | --- | --- | --- |
| `rusty.action(name)` | pede uma ação nativa (lista no [apêndice A da spec](MODS.md#apêndice-a-ações-nativas-para-rustyactionname)) | `works today` | o host confere a permissão e enfileira. Nome desconhecido não é erro aqui, a janela recusa. `new_tab*` e `split_*` pedem `spawn`; `copy*` e `paste` pedem `clipboard`. |
| `rusty.notify(text)` | notificação "nome: texto"; no máximo uma por segundo | `works today` | até 512 bytes no total. Texto vazio não é recusado (mostra só o nome). Na janela: aviso na barra de tarefas e linha no log. `notify` com opções ainda é `phase 2b`. |
| `rusty.pane.send_text(text, pane?)` | digita `text` no painel | `works today` | exige `spawn`. Sem `pane`, o painel focado. Até 64 KB. Use `"\r"` para Enter. |
| `rusty.pane.split(direction, opts?)` | divide o painel (`"vertical"` ou `"horizontal"`; `pane`, `profile`, `cwd`) | `works today` | exige `spawn`. Devolve o número do painel novo. Sem espaço ou falha ao iniciar: erro Lua. |
| `rusty.pane.close(pane?)`, `rusty.pane.focus(pane)`, `rusty.pane.focused()` | fecha, foca e informa o painel | `works today` | `false` quando o painel não existe. Focar traz a aba dele para a frente. |
| `rusty.pane.list(tab?)`, `rusty.pane.info(pane?)` | lista de painéis (sem `tab`, a aba ativa) e dados de um painel | `works today` | `info` devolve `id`, `tab`, `cwd`, `title`, `cols`, `rows`, `visible`, ou nil |
| `rusty.pane.process_name(pane?)` | nome do programa na frente do shell | `phase 2b` | |
| `rusty.pane.text(pane?, opts?)`, `rusty.pane.last_output(pane?)`, `rusty.pane.selection(pane?)` | lê o texto de um painel | `works today` | precisa de `pane_text`. `text`: tela mais `lines` linhas de histórico (até 5000). `last_output`: até 1 MB (o final). |

### 5.4 Abas

| Função | O que faz | Status | Notas |
| --- | --- | --- | --- |
| `rusty.tab.open(opts?)` | abre uma aba, com `profile`, `cwd` e `title` opcionais | `works today` | exige `spawn`. Devolve o número da aba. Perfil desconhecido ou falha ao iniciar: erro Lua. |
| `rusty.tab.close(tab)`, `rusty.tab.focus(tab)` | fecha e foca uma aba | `works today` | `false` quando a aba não existe. Fechar a última aba fecha a janela. |
| `rusty.tab.set_title(tab, title?)` | fixa o título (`nil` devolve ao programa) | `works today` | até 256 caracteres |
| `rusty.tab.list()`, `rusty.tab.focused()` | lista de abas e aba ativa | `works today` | cada item tem `id`, `title`, `cwd`, `pane`, `focused` |

### 5.5 Ambiente, processos, arquivos e área de transferência

| Função | O que faz | Status | Notas |
| --- | --- | --- | --- |
| `rusty.time.now()`, `rusty.time.format(fmt, t?)` | hora local e formatação no estilo `strftime` | `works today` | `now` devolve `year`, `month`, `day`, `hour`, `min`, `sec`, `wday` (1 = domingo), `yday`, `unix`. `format`: até 256 bytes. |
| `rusty.os.name()`, `rusty.os.home()`, `rusty.os.cwd()` | sistema, pasta pessoal e diretório do painel focado | `works today` | `os.name` é uma **função** e devolve `"windows"`. `os.cwd()` pode ser nil. |
| `rusty.env(name)` | variável de ambiente do Rusty | `works today` | nomes com `TOKEN`, `SECRET`, `PASSWORD`, `KEY` etc. devolvem `nil` |
| `rusty.spawn(program, args, opts)` | roda um programa, sem shell, e chama `on_done` | `phase 2b` | exige `spawn`; executa código com seus privilégios |
| `rusty.fs.read(path)`, `rusty.fs.kind(path)`, `rusty.fs.find_up(name, from?)` | lê arquivo, diz se é arquivo ou pasta, procura para cima | `phase 2b` | exige `fs_read`; só dentro da pasta do mod e dos projetos dos painéis |
| `rusty.path.join(...)`, `rusty.path.basename(path)`, `rusty.path.dirname(path)` | caminhos com `\` | `works today` | só texto; não tocam no disco |
| `rusty.clipboard.get()`, `rusty.clipboard.set(text)` | área de transferência | `works today` | exigem `clipboard`. `set` aceita até 1 MB; acima disso é erro. |
| `rusty.open_url(url)` | abre `http`, `https`, `file` ou `mailto` | `works today` | só dentro de um handler de `key` (gesto do usuário); fora dele é erro Lua |
| `rusty.search.open(query?)` | abre a busca do painel focado | `works today` | |
| `rusty.search.close()` | fecha a busca do painel | `phase 2b` | |

### 5.6 Interface

| Função | O que faz | Status | Notas |
| --- | --- | --- | --- |
| `rusty.ui.status.segment(opts)`, `rusty.ui.status.remove(id)` | segmento na barra de status | `phase 2b` | a barra ainda não existe |
| `rusty.ui.tab.decorate(tab, opts)`, `rusty.ui.tab.clear(tab)` | cor, ícone e distintivo numa aba | `phase 2b` | |
| `rusty.ui.palette.add(opts)`, `rusty.ui.palette.remove(id)` | item na paleta de comandos | `phase 2b` | a paleta ainda não existe |
| `rusty.ui.context_menu.add(opts)`, `rusty.ui.context_menu.remove(id)` | item no menu de contexto | `phase 2b` | |
| `rusty.ui.highlight.add(opts)`, `rusty.ui.highlight.remove(id)` | destaca texto por expressão regular | `phase 2b` | |
| `rusty.ui.glyph.replace(opts)`, `rusty.ui.glyph.restore(from)` | troca o desenho de um caractere | `phase 2b` | só o desenho; copiar continua com o original |
| `rusty.ui.overlay.open(opts)` | popup com título, widgets e eventos | `phase 2b` | um overlay por vez no processo |
| `Overlay:set(root)`, `Overlay:close()` | troca a árvore ou fecha o popup | `phase 2b` | |
| `rusty.ui.Text{}`, `rusty.ui.Row{}`, `rusty.ui.Column{}`, `rusty.ui.List{}`, `rusty.ui.Input{}`, `rusty.ui.Progress{}`, `rusty.ui.Spacer{}` | widgets de um popup | `phase 2b` | |

### 5.7 Configuração, temas e teclas

| Função | O que faz | Status | Notas |
| --- | --- | --- | --- |
| `rusty.config.get(key)` | lê uma chave do `rusty.conf` (exceto `[keys]` e perfis) | `phase 2b` | chave inexistente é erro; só leitura |
| `rusty.settings.get(key)` | lê uma configuração do próprio mod | `works today` | valor de `[mods.<nome>]` no `rusty.conf` ou o `default` do `mod.ini`; chave não declarada é erro |
| `rusty.theme.register(name, colors)`, `rusty.theme.set(name)`, `rusty.theme.current()` | registra e troca de tema | `phase 2b` | 16 cores ANSI exatas |
| `rusty.keys.bind(chord, fn)`, `rusty.keys.unbind(chord)` | atalho do mod | `phase 2b` | recusado se o `[keys]` do usuário já usa o atalho |

### 5.8 Temporizadores, regex e texto

| Função | O que faz | Status | Notas |
| --- | --- | --- | --- |
| `rusty.timer.every(ms, fn, opts?)`, `rusty.timer.after(ms, fn, opts?)`, `Timer:cancel()` | temporizadores opt-in | `phase 2b` | pausam com a janela sem foco; `every` mínimo 250 ms |
| `rusty.regex.compile(pattern, opts?)` | expressão regular sem retrocesso | `phase 2b` | sintaxe no apêndice B da spec |
| `rusty.str.width(text)`, `rusty.str.truncate(text, cells, ellipsis?)` | largura em células e corte | `works today` | caracteres largos contam 2 |

---

## 6. Luau para quem vem de outra linguagem

Luau é o Lua da Roblox, com tipos opcionais e algumas comodidades. Um mod é código Luau normal, com a API `rusty.*`
disponível como uma tabela global. Se você já escreveu Lua, pule para a [6.4](#64-sandbox-o-que-falta-e-o-que-require-faz).
A referência oficial é a [documentação do Luau](https://luau.org/), e a da linguagem em si (sintaxe, tabelas, metatabelas)
está no [manual do Lua 5.1](https://www.lua.org/manual/5.1/), que o Luau segue de perto.

### 6.1 Valores e tabelas

Lua tem poucos tipos: `nil`, `boolean`, `number` (um só tipo para inteiros e decimais), `string`, `table`, `function`.
Uma **tabela** serve de lista e de dicionário. Os índices de lista começam em `1`:

```lua
local tabs = 3
local name = "hello"
local ready = true
local nothing = nil

local colors = { "red", "green", "blue" }   -- lista: índices começam em 1
local tab = { id = 7, title = "build" }      -- dicionário: campos com nome

print(#colors, colors[1], tab.title)          -- 3  red  build
```

### 6.2 Funções e closures

Uma função é um valor. Uma função criada dentro de outra **guarda** as variáveis que usa (é uma *closure*):

```lua
local function counter()
    local n = 0
    return function()
        n = n + 1
        return n
    end
end

local next_id = counter()
print(next_id(), next_id())   -- 1  2
```

Os handlers de evento são closures assim: podem guardar estado entre chamadas, desde que o mod viva.

### 6.3 Erros e `pcall`

Um erro (`error("...")`, ou uma chamada inválida à API) interrompe a função. `pcall` roda uma função e devolve
`false` com a mensagem, em vez de deixar o erro subir:

```lua
local ok, err = pcall(function()
    error("something went wrong")
end)
print(ok, err)   -- false  [string "init.luau"]:2: something went wrong
```

Use `pcall` em volta de trechos que podem falhar por motivo externo. Um erro **não tratado** dentro de um handler
conta para a desativação (ver [seção 7](#7-permissões-limites-e-segurança)).

### 6.4 Sandbox: o que falta e o que `require` faz

**Não existem** neste motor: `io`, `package`, `load`, `loadstring`, `dofile`, `loadfile`, `task` (do Roblox).
**Vazios (`nil`)**: `os` e `debug`. Quem tentar usá-los recebe um erro como `attempt to index nil with 'time'`
(para `os.time()`), e `load("x")` dá `attempt to call a nil value`.

**Existem**: `math`, `string`, `table`, `utf8`, `bit32`, `buffer`, `coroutine`, `pcall`, `xpcall`, `pairs`, `ipairs`,
`select`, `typeof`, `tostring`, `tonumber`, e a API `rusty.*`.

> [!WARNING]
> Duas coisas que existem **mas não são contrato**: `getfenv` e `setfenv` (a especificação pede removê-las) e uma
> tabela `util` que o motor cria, com `clamp`, `trim` e `split`. Não dependa delas: podem sumir numa versão futura.
> Use `string` e `table`, que são do Luau.

**String patterns** são os padrões do Lua, não expressões regulares. Para expressões regulares, a API terá
`rusty.regex` (fase 2b, ainda não existe):

```lua
local line = "  ready: 3 tabs  "
local trimmed = string.match(line, "^%s*(.-)%s*$")          -- "ready: 3 tabs"
local label, count = string.match(trimmed, "(%a+): (%d+)")
print(label, tonumber(count) + 1)                            -- ready  4

for word in string.gmatch("one two three", "%a+") do
    print(word)
end
```

**Tipos opcionais** são anotações que o Luau aceita; o motor ignora os tipos na execução:

```lua
local function add(a: number, b: number): number
    return a + b
end
local total: number = add(2, 3)

local count = 0
count += 1                                    -- atribuição composta, como em outras linguagens

local hour = 14
local label = if hour < 12 then "morning" else "afternoon"
print(total, count, label)
```

**`require`** carrega outro arquivo da pasta do mod. É como um `import` simples:

```text
hello\
  init.luau      require("helpers")  e  require("lib/parse")
  helpers.luau   return { greet = function(n) return "hi " .. n end }
  lib\
    parse.luau   return { ... }
```

Regras do `require` do Rusty: o nome vira `nome.luau` dentro da pasta do mod; subpastas são aceitas com `/`
(`lib/parse`); `..`, caminhos absolutos e barras invertidas são recusados; cada módulo roda **uma vez** por VM e o
resultado fica em cache. Um arquivo que não existe é erro com o nome dele.

```lua
local ok, helpers = pcall(require, "helpers")
print(ok)   -- false, se helpers.luau não existir: o mod continua rodando
```

---

## 7. Permissões, limites e segurança

### 7.1 O modelo

Um mod é **uma VM isolada**, com três tipos de proteção:

1. **Isolamento.** Uma VM por mod, sem estado compartilhado. Um mod não enxerga o store de outro.
2. **Limites.** Memória por VM, tempo por chamada, tamanho de cada entrada e de cada saída, quantidade de
   notificações, de linhas de log e de inscrições.
3. **Permissões.** Declaradas no `mod.ini` e checadas a cada chamada. Sem a permissão, a chamada é um erro.

Um mod **não** tem rede, não lista pastas, não escreve arquivos (exceto o próprio store, pela API), não carrega DLL e
não chama a Win32.

### 7.2 Limites

| Limite | Padrão | Máximo | O que acontece ao passar |
| --- | --- | --- | --- |
| Memória da VM | 8 MB (`memory_mb`) | 64 MB | mod desativado, com a mensagem `reached its memory limit` |
| Tempo por chamada | 20 ms (`time_ms`) | 200 ms | mod desativado, com `ran past its time budget of 20 ms` |
| Erros de execução | 5 em 60 segundos | | mod desativado, com `too many errors, the last: ...` |
| Código (`init.luau` e cada `require`) | | 256 KB por arquivo | erro |
| Notificações | | 1 por segundo por mod | a mais devolve `false` |
| Linhas de log | | 100 por segundo por mod | as excedentes somem, sem aviso |
| Ações na fila | | 64 | `rusty.action` devolve `false` |
| Store | | 256 chaves, 64 KB | `rusty.store.set` devolve `false` |

### 7.3 O que acontece quando um mod se comporta mal

| O que aconteceu | O que o Rusty faz | O que você vê |
| --- | --- | --- |
| Erro de sintaxe ao carregar | mod desativado | `syntax error: init.luau:N: ...` no log |
| Erro ao carregar (código do topo) | mod desativado | a mensagem do erro, no log |
| Um handler quebra | a chamada falha, o erro vai para o log, o mod continua | `hello [error] ...` |
| Cinco erros em 60 segundos | mod desativado | `too many errors, the last: ...` |
| Loop infinito ou código lento demais | a chamada é cortada, mod desativado | `ran past its time budget` |
| Memória demais | mod desativado | `reached its memory limit` |
| Permissão faltando | erro na chamada (ou desativação, se for no topo) | `permission 'spawn' was not granted` |

Um mod desativado **não** perde o store. Para voltar a rodá-lo, corrija a causa e salve um arquivo do mod (ou reinicie
o Rusty).

### 7.4 Permissões que pedem atenção

- **`spawn`**: digitar num shell executa comandos. `rusty.pane.send_text` com `spawn` é tão perigoso quanto um atalho
  que roda um programa. Confira o `init.luau` antes de instalar.
- **`pane_text`**: o mod passa a ler tudo que aparece nos painéis, inclusive senhas exibidas na tela.
- **`clipboard`**: copia e cola. Um mod pode ler o que você copiou (senhas inclusive).

---

## 8. Depuração e solução de problemas

### 8.1 Onde ficam os logs

| Arquivo | O que tem |
| --- | --- |
| `%LOCALAPPDATA%\Rusty\mods.log` | tudo que o mod escreve com `rusty.log`/`print`, os erros de execução (`[error]`) e o motivo de cada desativação (`[host]`). |
| `%LOCALAPPDATA%\Rusty\mod-data\<nome>\store.txt` | o store do mod, em texto. |
| `%LOCALAPPDATA%\Rusty\crash.log` | pânicos do próprio Rusty. |

O formato de cada linha é `nome [nível] texto`. Níveis: `info`, `warn`, `error`, e `host` (quem decidiu algo sobre o
mod, como desativar).

```text
hello [info] loaded hello 1.0.0, api 1
hello [error] [string "init.luau"]:4: attempt to index nil with 'name'
hello [host] disabled: too many errors, the last: [string "init.luau"]:4: attempt to index nil with 'name'
```

O `[string "init.luau"]:4:` é o arquivo e a linha, como o Luau os informa. Esse erro, com `'name'`, é de um código como
`ev.profile.name`: `profile` não está no evento `tab_opened` nesta versão, então `ev.profile` é `nil`. Confira os
campos na [seção 4.3](#43-eventos-e-campos).

> [!NOTE]
> Na janela, as ações que um mod pede (e as recusadas) aparecem no stderr, com o prefixo `rterm: mods:`, e `RTERM_MODS_LOG=1` mostra cada pedido. O build de release é do subsistema GUI, então
> o stderr não aparece no console; redirecione (`rterm.exe 2> saida.txt`) ou use o `mods.log`.

### 8.2 Checklist

1. **O mod não faz nada.**
   - A pasta se chama igual ao `name` do `mod.ini`? (`mod.ini says ... but the folder is ...`)
   - O arquivo se chama `mod.ini` e não `mod.ini.txt`? (no Explorador, ative "Extensões de nome de arquivo".)
   - `main` aponta para um arquivo que existe?
   - O mod está em `[mods] enabled`?
2. **Aparece `disabled: mod.ini ...`.** Vá à linha indicada e leia a mensagem (seção [3](#erros-de-modini-o-que-você-vê)).
3. **Aparece `syntax error: init.luau:N`.** Abra o arquivo na linha N. Os erros mais comuns: `=` em vez de `==`,
   `end` faltando, `then` esquecido, aspas desbalanceadas.
4. **Aparece `permission '...' was not granted`.** Acrescente a permissão ao `mod.ini` e reabilite o mod.
5. **Aparece `unknown event`.** Confira o nome na [seção 4.3](#43-eventos-e-campos): o nome é em minúsculas com `_`
   (`tab_opened`, não `TabOpened`).
6. **Aparece `attempt to index nil` ou `attempt to call a nil value`.** A função não existe nesta versão. Veja a
   [seção 5](#5-cheat-sheet-da-api) e confira se a linha está marcada `works today`.
7. **Aparece `ran past its time budget`.** Um laço não termina, ou o trabalho por evento é grande demais. Faça o trabalho
   em partes, ou use o evento certo (`command_finished` em vez de um laço sobre `pane_text`). Aumentar `time_ms` só
   se for mesmo necessário: o limite máximo é 200 ms.
8. **Aparece `rusty-luau.dll not found`.** O motor precisa estar ao lado do `rterm.exe` ou em
   `%LOCALAPPDATA%\Rusty`. Num build local, rode `scripts/build-luau.sh` (ou `.\build-luau.ps1` no Windows) e copie
   `target\mods\rusty-luau.dll` para o lado do `rterm.exe`.
9. **Nada aparece no log.** Confira se `%LOCALAPPDATA%\Rusty\` existe e se o mod foi habilitado. Um mod que não
   chega a carregar só escreve linhas `[host]`.
10. **O mod funciona, mas a mudança não aparece.** Salve o `init.luau` de novo. Um módulo em subpasta (`lib\`) não
    dispara a recarga sozinho, então salve também o `init.luau`.

---

## 9. Receitas e exemplos

Cada receita usa só o que está `works today`. O resultado esperado de cada uma é o que o host desta versão escreve.

### Receita 1. Registrar cada aba aberta e fechada

Mantém a contagem de abas abertas e escreve uma linha a cada abertura e fechamento. Não precisa de permissão.

**`mod.ini`**

```ini recipe=tab-log
name = tab-log
version = 1.0.0
main = init.luau
api = 1
```

**`init.luau`**

```lua recipe=tab-log
-- Logs every tab that opens or closes, with how many are open now.
local open = 0

rusty.on("tab_opened", function(ev)
    open = open + 1
    rusty.log("tab " .. ev.tab .. " opened, " .. open .. " open")
end)

rusty.on("tab_closed", function(ev)
    open = open - 1
    rusty.log("tab " .. ev.tab .. " closed, " .. open .. " open")
end)
```

**Resultado esperado** (dois eventos de abertura e um de fechamento):

```text
tab-log [info] tab 1 opened, 1 open
tab-log [info] tab 2 opened, 2 open
tab-log [info] tab 1 closed, 1 open
```

### Receita 2. Contar comandos e falhas no store

Conta os comandos que terminaram e quantos falharam. Os números sobrevivem a um reinício, porque ficam no store.

**`mod.ini`**

```ini recipe=command-count
name = command-count
version = 1.0.0
main = init.luau
api = 1
```

**`init.luau`**

```lua recipe=command-count
-- Counts finished commands and failures in the mod's store, so the numbers survive a restart.
rusty.on("command_finished", function(ev)
    local total = (rusty.store.get("commands") or 0) + 1
    rusty.store.set("commands", total)

    if ev.exit_code ~= nil and ev.exit_code ~= 0 then
        rusty.store.set("failed", (rusty.store.get("failed") or 0) + 1)
    end
    rusty.log("command " .. total .. " finished, exit " .. tostring(ev.exit_code))
end)
```

**Resultado esperado** (três comandos: código 0, código 1 e código desconhecido):

```text
command-count [info] command 1 finished, exit 0
command-count [info] command 2 finished, exit 1
command-count [info] command 3 finished, exit nil
```

O store fica com `commands = 3` e `failed = 1`. Para ver os números, abra
`%LOCALAPPDATA%\Rusty\mod-data\command-count\store.txt`.

### Receita 3. Avisar quando um comando longo termina

Mostra uma notificação quando um comando demora dez segundos ou mais. Comandos rápidos não fazem barulho.

**`mod.ini`**

```ini recipe=long-command-notify
name = long-command-notify
version = 1.0.0
main = init.luau
api = 1
```

**`init.luau`**

```lua recipe=long-command-notify
-- Shows a notice when a command runs for at least ten seconds.
local LONG_MS = 10000

rusty.on("command_finished", function(ev)
    if ev.duration_ms ~= nil and ev.duration_ms >= LONG_MS then
        rusty.notify("command took " .. math.floor(ev.duration_ms / 1000) .. " s")
    end
end)
```

**Resultado esperado**: um comando de 500 ms não gera nada; um de 15 000 ms gera
`long-command-notify: command took 15 s`. A notificação é limitada a uma por segundo.

### Receita 4. Digitar um comando com Ctrl+Alt+G

Quando você aperta Ctrl+Alt+G, o Rusty digita `git status` e Enter no painel focado. A tecla é engolida: o programa
do painel não a recebe. **Precisa de `spawn`**, porque digitar num shell executa comandos.

**`mod.ini`**

```ini recipe=key-snippet
name = key-snippet
version = 1.0.0
main = init.luau
api = 1
permissions = spawn
```

**`init.luau`**

```lua recipe=key-snippet
-- Ctrl+Alt+G types "git status" and Enter into the focused pane.
-- Needs the spawn permission: typing into a shell runs commands.
rusty.on("key", function(ev)
    if ev.ctrl and ev.alt and ev.key == "g" then
        rusty.pane.send_text("git status\r", ev.pane)
        return "consume"
    end
end)
```

**Resultado esperado**: Ctrl+Alt+G gera um pedido de digitação no painel e consome a tecla; as outras teclas passam.
Sem `spawn` no `mod.ini`, o mod é desativado no carregamento com `permission 'spawn' was not granted`.

### 9.1 Exemplos de `docs/mods-examples/`

Os nove exemplos mostram a API completa, incluindo funções da fase 2b. Eles **não rodam por inteiro hoje**, mas os
`mod.ini` deles (com `[setting.*]`) já são lidos. Falta, em cada um:

| Exemplo | Permissões | Estado hoje |
| --- | --- | --- |
| [`auto-tab-title`](mods-examples/auto-tab-title/) | nenhuma | `phase 2b`: falta `pane.process_name` e `timer.after` |
| [`clock`](mods-examples/clock/) | nenhuma | `phase 2b`: falta `timer.every` e `ui.status.segment` |
| [`command-duration`](mods-examples/command-duration/) | nenhuma | `phase 2b`: falta `ui.tab.decorate`, `ui.tab.clear` e `notify` com opções |
| [`copy-last-output`](mods-examples/copy-last-output/) | `clipboard` | `phase 2b`: falta `ui.palette.add` e `notify` com opções |
| [`git-branch`](mods-examples/git-branch/) | `fs_read` | `phase 2b`: falta `fs.*` e `ui.status.*` |
| [`kitchen-sink`](mods-examples/kitchen-sink/) | `clipboard` | `phase 2b`: falta `config.get`, `keys.bind`, `theme.*` e `ui.*` |
| [`quick-snippets`](mods-examples/quick-snippets/) | `spawn` | `phase 2b`: falta `keys.bind` e `ui.*` |
| [`theme-by-time`](mods-examples/theme-by-time/) | nenhuma | `phase 2b`: falta `theme.set` e `timer.every` |
| [`url-highlight`](mods-examples/url-highlight/) | nenhuma | `phase 2b`: falta `regex.compile`, `ui.highlight.add` e `ui.palette.add` |

O que o exemplo usa está marcado no topo do `init.luau` com `Needs phase 2`. A intenção é que, quando as funções que faltam
chegarem, o exemplo rode sem edição, e a nota saia junto.

---

## 10. Roadmap e como pedir uma função

### 10.1 O que vem

| Etapa | Entrega | Estado |
| --- | --- | --- |
| Fase 1 | motor Luau, host, API de núcleo (`rusty.on`, `log`, `store`, `action`, `notify`, `pane.send_text`), testes | `works today` |
| Fase 2a | **ligação na janela**: `[mods] enabled`, despacho de eventos, execução dos pedidos, recarga a quente, aviso na barra de tarefas | `works today` |
| Fase 2b, primeira parte | configurações (`[setting.*]`, `rusty.settings`), `rusty.time`, `rusty.os`, `rusty.env`, `rusty.path`, `rusty.str`, API de abas e painéis, texto do painel, área de transferência, `rusty.open_url`, `rusty.search.open`, `rusty.api.has` | `works today` |
| Fase 2b, o resto | barra de status, popups (overlays), paleta de comandos, menus de contexto, destaques, timers opt-in, `rusty.fs`, `rusty.spawn`, `rusty.regex`, `rusty.config.get`, `notify` com opções, evento `output_line`, `rusty.pane.process_name`, `rusty.search.close`, seção **Mods** no `rusty-config`, temas e teclas de mod | `phase 2b` |
| Depois | `rusty mod check` (validar sem abrir o terminal), `rusty mod run` (rodar com eventos gravados) | `phase 2b` |

### 10.2 Como pedir uma função

Uma função nova entra na API quando alguém mostra um problema real. Para propor:

1. **Descreva o problema**, não a função: "quero ler a saída do último comando sem copiar" é melhor do que
   "quero `rusty.pane.last_output`".
2. **Mostre o código que você gostaria de escrever.** Um trecho de 10 linhas basta.
3. **Diga a permissão que ela precisaria.** Se for uma leitura do que está na tela, é `pane_text`; se executa algo, é `spawn`.
4. **Diga por que `rusty.action` ou um evento não resolve.** Muitas vezes resolve, e isso economiza uma função.

Os pontos em aberto (o que fazer com o limite do store, a checagem de nomes de ação, a versão do ABI) estão na
[seção 16 da referência técnica](MODS.md#16-pendências-e-perguntas-em-aberto). Opinião sobre eles é bem-vinda.

### 10.3 Compatibilidade

- Dentro da **mesma versão de API**, o Rusty só acrescenta: funções novas, campos novos em eventos, opções novas.
  Um mod escrito para `api = 1` continua funcionando.
- Mudança que quebra (renomear, tirar uma função) só vem com um novo número de `api`, e a versão anterior continua
  carregando por pelo menos uma versão de produto, com um aviso no log.
- Campos de evento: ignore os que você não conhece.

---

## 11. Compartilhando um mod

### 11.1 Formato do pacote

Um mod é distribuído como um **zip** com uma pasta na raiz, com o mesmo nome do mod:

```text
hello-1.0.0.zip
  hello/
    mod.ini
    init.luau
    README.md        opcional, mas recomendado: o que faz, permissões e como configurar
    helpers.luau     opcional
```

Para instalar: extraia a pasta `hello` dentro de `%APPDATA%\Rusty\mods\`.

### 11.2 Regras de nomes e versões

- **Nome**: minúsculas, dígitos e hífen (`git-branch`, `clock2`). Até 48 bytes. Igual à pasta.
- **Versão**: `major.minor.patch`, como `1.2.0`. Aumente o `minor` para recursos novos e o `patch` para correções.
- **`api = 1`** é a versão da API para a qual o mod foi escrito. Um mod com `api = 2` não roda num Rusty que só conhece a 1,
  e recebe a mensagem `unsupported api 2, this build provides api 1`.

### 11.3 Checklist antes de publicar

- [ ] O `mod.ini` passa sem erro (o formato está na [seção 3](#3-referência-do-modini)).
- [ ] Só as permissões de que o código precisa estão listadas, e o README explica por quê.
- [ ] Nenhum segredo no código ou no pacote (tokens, senhas, caminhos pessoais).
- [ ] O mod roda com `time_ms` e `memory_mb` padrão, ou o README diz por que não.
- [ ] Os textos que aparecem na tela estão em inglês, como o resto do Rusty.
- [ ] Você testou salvando o arquivo (recarga) e conferiu o `mods.log`.

### 11.4 Uma ideia para depois (não existe)

Um registro público de mods, com busca e atualização, é uma **ideia**. Não há registro, nem assinatura de pacotes:
instalar um mod é copiar uma pasta, e a confiança é a da origem. Se isso um dia existir, precisa de assinatura e de
revisão das permissões antes de publicar. Até lá, compartilhe o zip pelo canal que você já usa.
