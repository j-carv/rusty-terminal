# Modelos de mod

**Português** · [English](../MODDING.en.md)

Esta pasta tem o ponto de partida de um mod do Rusty. Copie uma pasta para `%APPDATA%\Rusty\mods\` e edite.

| Pasta | O que é |
| --- | --- |
| [`hello/`](hello/) | o mod de cinco minutos do guia: registra abas, conta com o store e avisa a cada dez. Usa só o que está `works today`. |

## Usando o `hello`

1. Copie `hello\` para `%APPDATA%\Rusty\mods\` (a pasta se chama `hello`, igual ao `name` do `mod.ini`).
2. Habilite no `rusty.conf`: `[mods]` com `enabled = hello`.
   Esse passo chega com a próxima integração; hoje o host já carrega o mod, mas a janela ainda não liga.
3. Abra `%LOCALAPPDATA%\Rusty\mods.log` e veja as linhas `hello [info] ...`.

O passo a passo completo, com o que você deve ver em cada etapa, está no guia:
[MODDING.md](../MODDING.md) (português) ou [MODDING.en.md](../MODDING.en.md) (English).

## Ao criar o seu próprio mod a partir daqui

- Troque `name` (e o nome da pasta) e mantenha as mesmas regras: minúsculas, dígitos e hífen.
- Deixe `api = 1`. Só mude `version` ao publicar uma nova versão.
- Adicione permissões só quando o código precisar delas (`permissions = ...`), e explique no README do seu mod.
- Não ponha segredos no código. O guia tem a lista completa do que um mod pode e não pode fazer.

Para testar sem abrir o terminal, o caminho é o de `tests/mods_host.rs`: ele carrega mods de uma pasta temporária com o
motor real (ver o passo 6 do guia).
