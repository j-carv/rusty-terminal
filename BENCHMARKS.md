# Benchmarks

Historico gerado por `scripts/bench.sh` (Wine) e `scripts/bench.ps1` (Windows nativo).
Numeros sob Wine incluem DLLs do Wine e nao sao iguais aos do Windows real; compare apenas
linhas do mesmo ambiente.

\* Linha M11A: o working set/private vem do Wine (`scripts/bench.sh`, release com `opt-level = 2`); a vazao vem de `cargo test --release --test throughput -- --ignored --nocapture` (so o nucleo VT+grid+scrollback, sem janela nem ConPTY), melhor de 5 execucoes numa maquina compartilhada. Antes do M11 parte A (`opt-level = "z"`, parser byte a byte): 42 / 46 / 48 / 72 MB/s e 100 MB em 2,5 s. Detalhes em `PROGRESS.md` ("M11 parte A").

| Data | Milestone | Commit | Ambiente | .exe (bytes) | Working set (KB) | Private (KB) | Startup | Latencia | Throughput |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2026-11-01 | M0 | 5966ac1 | wine | 262144 | 7756 | 1844 | n/a | n/a | n/a |
| 2026-11-01 | M3 | d06306e | wine (janela vazia: 22712 KB) | 453120 | 27012 | 9988 | n/a | n/a | n/a |
| 2026-11-01 | M4 | 0302f32 | wine (janela vazia: 23788 KB) | 471040 | 27964 | 9988 | n/a | mediana 1,8 ms / p95 2,3 ms tecla-pixel (keyecho, Wine+Xvfb, 104 amostras) | n/a |
| 2026-11-02 | M11A | f3c0b3d | wine (janela vazia: 23800 KB) | 593920 | 28020 | 10084 | n/a | n/a | nucleo puro (Linux, 120x30, 64 KiB/chunk): ASCII+CRLF 252 MB/s, SGR 124 MB/s, Unicode 145 MB/s, TUI 234 MB/s; 100 MB de texto em 0,42 s* |
