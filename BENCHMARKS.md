# Benchmarks

Historico gerado por `scripts/bench.sh` (Wine) e `scripts/bench.ps1` (Windows nativo).
Numeros sob Wine incluem DLLs do Wine e nao sao iguais aos do Windows real; compare apenas
linhas do mesmo ambiente.

| Data | Milestone | Commit | Ambiente | .exe (bytes) | Working set (KB) | Private (KB) | Startup | Latencia | Throughput |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2026-11-01 | M0 | 5966ac1 | wine | 262144 | 7756 | 1844 | n/a | n/a | n/a |
| 2026-11-01 | M3 | d06306e | wine (janela vazia: 22712 KB) | 453120 | 27012 | 9988 | n/a | n/a | n/a |
