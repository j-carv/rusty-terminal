# Como publicar um release

Um release é uma **tag** `v*` no GitHub, com os arquivos e as notas montados pelo CI. O workflow
`.github/workflows/release.yml` compila o Rusty no Windows, monta o pacote e cria o GitHub Release. Nada de publicação
manual: quem publica é o CI, com o `GITHUB_TOKEN` embutido e `permissions: contents: write`.

O workflow tem **dois gatilhos**, e os dois rodam os mesmos passos:

- **Push de tag** (caminho A): a tag `v*` é empurrada e é ela que se publica.
- **Disparo manual** (caminho B, `workflow_dispatch`): você informa a tag e o commit (ou branch) a construir. Se a tag
  ainda não existe, o `gh release create` a cria no commit construído. Serve quando o push de tag não está disponível.

## Versões

- **Número:** SemVer (`MAIOR.MENOR.PATCH`), e a versão de pré-release leva o sufixo `-alpha.N`, `-beta.N` ou `-rc.N`.
  Exemplo da primeira versão: `0.1.0-alpha.1`, com a tag `v0.1.0-alpha.1`.
- **Cargo:** só `MAIOR.MENOR.PATCH`. Os `version` de `Cargo.toml`, `prompt/Cargo.toml` e `utils/Cargo.toml` ficam
  iguais (`0.1.0` na primeira versão); o sufixo de pré-release não entra no Cargo. O `.exe` leva essa versão no recurso
  de versão, porque `build.rs` lê o Cargo. Por isso o `rterm.exe` mostra `0.1.0` no release `0.1.0-alpha.1`.
- **Pré-release:** tag com `-alpha`, `-beta` ou `-rc` sai marcada como pré-release. Uma tag sem sufixo sai como release
  normal. Não publique uma tag sem sufixo enquanto a validação em Windows real estiver pendente.
- **Nunca reaproveite um número.** Se uma tag saiu com defeito, publique o próximo (`-alpha.2`) em vez de mover a tag.

## Passo a passo

1. **Gate verde** na branch de release: `CHECK_DISPLAY=<n> scripts/verify.sh` (Linux + Wine) ou `.\verify.ps1`
   (Windows). A árvore precisa estar limpa.
2. **Versão no Cargo** (só se for uma versão nova): ajuste os três `Cargo.toml` e o `Cargo.lock` (`cargo build`
   atualiza), e rode o gate de novo.
3. **CHANGELOG.md**: mova o conteúdo de `## [Não lançado]` para uma seção `## [X.Y.Z-alpha.N] - AAAA-MM-DD`. O workflow
   procura exatamente `## [<versão>]` e usa essa seção como corpo das notas. Sem ela, o release não é criado.
4. **Conferência local (opcional):** `scripts/package-release.sh X.Y.Z-alpha.N` faz o mesmo pacote no Linux, com
   cross-compilação MinGW. Ele grava em `dist/` (que não é versionado: não faça `git add` dessa pasta). Confira com
   `cd dist && sha256sum -c SHA256SUMS.txt`. O binário gerado no Linux não é o que vai para o release: o oficial sai do
   Windows.
5. **Commit** da versão e do changelog (um commit por tarefa, como no resto do repositório) e **push** da branch.
6. **Publique**, por um dos dois caminhos:

   - **Caminho A, tag e push da tag**, apontando para o commit de release:

     ```sh
     git tag -a v0.1.0-alpha.1 -m "Rusty v0.1.0-alpha.1"
     git push origin v0.1.0-alpha.1
     ```

   - **Caminho B, disparo manual**, sem push de tag: ver "Disparo manual" abaixo.

7. **Acompanhe** o workflow `Release` na aba Actions. Quando terminar, o release aparece em
   `https://github.com/<dono>/<repositório>/releases`.

## Disparo manual (workflow_dispatch)

Pré-requisito: o `release.yml` precisa estar na branch padrão (`main`). O GitHub só mostra o botão "Run workflow" de um
workflow que existe nela, e o disparo pela API lê o arquivo do `ref` do próprio disparo, que deve ser `main`.

Entradas:

- `tag` (obrigatória): `vX.Y.Z` ou `vX.Y.Z-alpha.N` / `-beta.N` / `-rc.N`, por exemplo `v0.1.0-alpha.1`.
- `ref` (padrão `main`): o commit, branch ou tag a construir e marcar. Para publicar um commit específico, informe o SHA
  completo.

Como disparar:

- **Aba Actions:** Actions → Release → Run workflow → Branch `main`, preencha `tag` e `ref`.
- **gh CLI:**

  ```sh
  gh workflow run release.yml --ref main -f tag=v0.1.0-alpha.1 -f ref=<sha-do-commit>
  ```

- **API REST:** `POST /repos/<dono>/<repositório>/actions/workflows/release.yml/dispatches`, com o corpo JSON abaixo
  (por exemplo, `gh api -X POST repos/<dono>/<repositório>/actions/workflows/release.yml/dispatches --input disparo.json`):

  ```json
  { "ref": "main", "inputs": { "tag": "v0.1.0-alpha.1", "ref": "<sha-do-commit>" } }
  ```

O que o disparo faz: checkout do `ref`; as conferências do passo de versão (abaixo); build e pacote como no caminho A; e
o `gh release create` com `--target` no commit construído. Se a tag não existe, ela é criada nesse commit, como tag leve
(aponta direto para o commit, sem mensagem). Se a tag já existe, ela tem de apontar para esse commit; senão o disparo para
antes do build. Nada é sobrescrito: se já houver release para a tag, o disparo para antes do build.

Antes de disparar, confira no commit o gate verde (passo 1) e a seção `## [<versão>]` no CHANGELOG.md.

## O que o release.yml faz

1. **Entrada e conferências**, antes do build (falha rápido): valida a tag (`vX.Y.Z` ou `vX.Y.Z-alpha.N` / `-beta.N` /
   `-rc.N`), deriva a versão (sem o `v`) e decide se é pré-release. Confere que `Cargo.toml`, `prompt/Cargo.toml` e
   `utils/Cargo.toml` têm a versão base; que o CHANGELOG tem a seção `## [<versão>]`; que não existe release para a tag;
   e que a tag, se já existe no remoto, aponta para o commit construído. Esse commit é o HEAD do checkout.
2. Instala o MinGW-w64 (gcc e g++ de x86_64) pelo `pacman` do MSYS2 que vem no runner (`C:\msys64`) e põe o
   `mingw64\bin` no PATH. O alvo `x86_64-pc-windows-gnu` é adicionado com `rustup target add`.
3. Roda `scripts\package-release.ps1 -Version <versão>`: confere que o Cargo tem a mesma versão base, compila em release
   com `-D warnings`, gera `target\mods\rusty-luau.dll` e `rusty_mods.dll` (mods-dll, no mesmo build de release), confere o tamanho (`rterm.exe` < 1 MiB) e monta o zip, o `rterm.exe` e o `SHA256SUMS.txt` (com `-SkipMsi`: o MSI não entra aqui).
3a. Roda o passo **MSI** (`scripts\build-msi.ps1`, com `continue-on-error: true`): instala o WiX 3 se faltar, monta o MSI e acrescenta o hash dele ao `SHA256SUMS.txt`. Se ele falhar, o release sai **sem o MSI** (zip, `rterm.exe` e `SHA256SUMS.txt` saem igual), as notas dizem `MSI: not built in this run, see the run log`, e os logs do candle e do light vão como artefato `msi-build-logs`.
4. Monta as notas: a seção da versão do CHANGELOG, o status (validado sob Wine; validação em Windows real pendente, com
   link para `docs/WINDOWS-CHECKLIST.md`), a nota de licença e a lista de SHA-256.
5. Roda `gh release create` com `--target` (o commit construído), `--title "Rusty <tag>"`, `--notes-file` e `--prerelease`
   quando for pré-release. No caminho A acrescenta `--verify-tag`, porque a tag já tem de existir; no caminho B não,
   porque a tag pode não existir ainda. Os arquivos publicados são `rusty-<versão>-windows-x64.zip`, `rterm.exe` e
   `SHA256SUMS.txt`, mais `rusty-<versão>-windows-x64.msi` quando o passo MSI montou o arquivo.
   O mesmo passo monta, com esse MSI dentro, o instalador com janela `rusty-<versão>-windows-x64-setup.exe`
   (`scripts\build-setup.ps1`), que também entra no `SHA256SUMS.txt` e no release.

O zip tem uma pasta de topo, `rusty-<versão>-windows-x64/`, com o layout do repositório: `rterm.exe`,
`rusty-config.exe`, `rusty-prompt.exe`, `rusty-utils.exe`, `rusty-luau.dll`, `rusty_mods.dll`, `scripts/install.ps1`,
`scripts/uninstall.ps1`, `shell/rusty-init.ps1`, `utils/shell/rusty-unix.ps1`, a documentação e `VERSION.txt`. Para
instalar: extrair, e depois `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install.ps1 -AddToPath`.

O MSI sai da mesma pasta de pacote (`scripts/build-msi.ps1`, WiX Toolset v3 com `candle` e `light`; o passo
"WiX Toolset v3" do release instala o WiX pelo Chocolatey se ele não estiver no runner). Ele é a instalação recomendada
(`docs/INSTALL.md`, "Instalador MSI"). Sua versão de produto é `X.Y.Z.N` (alpha.k → k, beta.k → 100+k, rc.k → 200+k,
final → 300); o `UpgradeCode` e os GUIDs dos componentes estão em `installer/rusty.wxs` e não mudam entre releases. Quem
mudar a lista de arquivos do pacote tem de mudar também o `installer/rusty.wxs` (o `msi-check` do gate acusa a diferença).

Para montar o MSI sem o release: `scripts/build-msi.sh <versão>` (Linux, `wixl`, do pacote `wixl` do Ubuntu) ou
`MSI_TOOL=wix3 scripts/build-msi.sh <versão>` (Git Bash, com o WiX 3 no PATH). Um MSI de Linux é só para conferência:
o oficial é o do Windows.

## O que o ci.yml faz

Roda em push e pull request para `main`, `agent` e `claude/rusty-terminal-handoff-5tehp2`.

- **linux** (bloqueante): `cargo fmt --check`, `clippy -D warnings`, testes do núcleo (nativos), `check-deps`,
  `check-ps1-parity`, `install-check.py`, `msi-check.py` (com `wixl` instalado pelo apt) e a pureza de `src/core`.
- **windows-build** (bloqueante): build de release `x86_64-pc-windows-gnu`, `build-luau.ps1`, `check-size.ps1` e os
  testes do Windows que não têm ramo de tolerância ao Wine (`resources`, `glyphs_render`, `fallback_render`,
  `mods_host`, `mods_examples`). Três testes de `fallback_render` saem deste passo (`--skip`, com o motivo no `ci.yml` e
  em `BLOCKED.md`, "CI real: fallback_render"); eles continuam no gate Wine e no `windows-verify`.
- **Toolchain**: `rust-toolchain.toml` fixa o Rust (1.97.0, com rustfmt e clippy). O CI e o gate usam a mesma versão.
  Sem o arquivo, o CI pegava o stable do dia, e o clippy de 1.99 reprovou código que passa em 1.97. Para trocar a
  versão: edite o arquivo, rode o gate inteiro e registre no `PROGRESS.md`.
- **windows-verify** (**não bloqueante**, `continue-on-error: true`): roda `scripts\verify.ps1` num Windows de verdade
  com o mesmo alvo do release. O log vai como artefato `verify-logs-windows`. Este job é o primeiro sinal de validação
  no Windows real: quando ele estiver verde de forma consistente, tire o `continue-on-error`.
- **msi-smoke** (**não bloqueante**, `continue-on-error: true`): monta o pacote com o MSI (`package-release.ps1`), instala
  o `.msi` por usuário com `msiexec /i ... /qn /l*v`, confere arquivos, menu de contexto, atalho, PATH e os executáveis
  (`scripts\msi-smoke.ps1`), desinstala com `msiexec /x` e confere a remoção. Quando falha, os logs do msiexec vão como
  artefato `msi-smoke-logs`. Mesma regra do `windows-verify`: tirar o `continue-on-error` só depois de verde seguido.

Um CI verde **não** é validação no Windows: o job `windows-verify` é o que diz isso, e ele não bloqueia nada enquanto
estiver com `continue-on-error`.

## Verificar um download

Depois de baixar, confira os arquivos contra `SHA256SUMS.txt`:

```sh
sha256sum -c SHA256SUMS.txt                   # Linux ou Git Bash, na pasta dos downloads
```

```powershell
Get-FileHash -Algorithm SHA256 rusty-0.1.0-alpha.1-windows-x64.zip   # compare com a linha do arquivo
```

## Retirar um release (yank)

Um release com defeito grave sai do ar sem apagar o histórico:

1. Marque como pré-release (se ainda não for) e escreva na descrição o problema e a versão que o substitui:
   `gh release edit v0.1.0-alpha.1 --prerelease --notes "..."`.
2. Para tirar os arquivos do ar: `gh release delete v0.1.0-alpha.1 --yes`. A tag continua.
3. Para apagar também a tag: `gh release delete v0.1.0-alpha.1 --yes --cleanup-tag`. Faça isso só se a tag nunca tiver
   sido usada por ninguém; do contrário, deixe a tag e publique a correção como nova versão.
4. Corrija, aumente o número (`-alpha.2`) e publique de novo. Não reutilize o número.

## Limitações conhecidas do processo

- O MSYS2 do runner é o que a imagem `windows-latest` traz em `C:\msys64`. Se a imagem mudar, o passo de MinGW falha
  com uma mensagem clara; ajuste o caminho no workflow.
- As actions estão pinadas por tag completa (`actions/checkout@v4.2.2`, `actions/upload-artifact@v4.6.2`). Trocar a
  versão é uma decisão deliberada, numa mudança própria.
- O `.exe` não é bit a bit idêntico entre builds diferentes (o caminho de build e a versão do gcc entram no binário).
  Os SHA-256 valem para os arquivos publicados, não para uma recompilação.
- `dist/` não está no `.gitignore`: não faça `git add` dessa pasta.
- O workflow de release não roda o gate completo. O gate roda na branch (`verify.sh` e `verify.ps1`); a tag, ou o `ref`
  do disparo manual, deve apontar para um commit em que ele já passou.
- No disparo manual, o `GITHUB_SHA` do workflow é o do branch de onde ele foi disparado, não o do `ref` informado. Por
  isso o commit publicado vem do checkout (`git rev-parse HEAD`), e é ele que aparece em `VERSION.txt` e nas notas.
- O disparo manual só funciona depois que `release.yml` estiver em `main` (ver "Disparo manual").
