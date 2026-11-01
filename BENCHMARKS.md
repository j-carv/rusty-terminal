# Benchmarks

Historico gerado por `scripts/bench.sh` (Wine) e `scripts/bench.ps1` (Windows nativo).
Numeros sob Wine incluem DLLs do Wine e nao sao iguais aos do Windows real; compare apenas
linhas do mesmo ambiente.

| Data | Milestone | Commit | Ambiente | .exe (bytes) | Working set (KB) | Private (KB) | Startup | Latencia | Throughput |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2026-11-01 | M0 | 5966ac1 | wine | 262144 | 7756 | 1844 | n/a | n/a | n/a |
| 2026-11-01 | M3 | d06306e | wine (janela vazia: 22712 KB) | 453120 | 27012 | 9988 | n/a | n/a | n/a |
| 2026-11-01 | M4 | 0302f32 | wine (janela vazia: 23788 KB) | 471040 | 27964 | 9988 | n/a | mediana 1,8 ms / p95 2,3 ms tecla-pixel (keyecho, Wine+Xvfb, 104 amostras) | n/a |
