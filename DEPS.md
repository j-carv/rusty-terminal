# Dependências aprovadas

O `Cargo.toml` não pode ter nada em `[dependencies]`, `[build-dependencies]` ou `[dev-dependencies]`
fora desta tabela (checado por `scripts/check-deps.sh` e `scripts/check-deps.ps1`).
O agente propõe em `BLOCKED.md`; só o humano aprova aqui.

Lista vazia: o projeto não usa nenhum crate externo.

| Crate | Versão | Motivo | Aprovado por | Data |
| --- | --- | --- | --- | --- |
| Luau (vendor/luau) | 0.745 | VM e compilador oficial da linguagem dos mods (MIT; fonte vendorizado sem alteracoes, commit 2a3d8937c19c8fd9f7b72b6ec9068c62760e6588; nao e crate: compilado por scripts/build-luau.sh em rusty-luau.dll, carregada so com mod habilitado). Reimplementar custaria muito mais que ~2 semanas. | usuario (pedido de mods em Luau) | 2026-11-02 |
