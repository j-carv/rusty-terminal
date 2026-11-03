# Benchmarks

Historico gerado por `scripts/bench.sh` (Wine) e `scripts/bench.ps1` (Windows nativo).
Numeros sob Wine incluem DLLs do Wine e nao sao iguais aos do Windows real; compare apenas
linhas do mesmo ambiente.

\* Linha M11A: o working set/private vem do Wine (`scripts/bench.sh`, release com `opt-level = 2`); a vazao vem de `cargo test --release --test throughput -- --ignored --nocapture` (so o nucleo VT+grid+scrollback, sem janela nem ConPTY), melhor de 5 execucoes numa maquina compartilhada. Antes do M11 parte A (`opt-level = "z"`, parser byte a byte): 42 / 46 / 48 / 72 MB/s e 100 MB em 2,5 s. Detalhes em `PROGRESS.md` ("M11 parte A").

\* Linha M11B (`scripts/bench.sh`, tudo sob Wine 9 + Xvfb, release com `opt-level = "s"`): Startup = mediana/p95 de 15 execucoes do `main` ate o primeiro `WM_PAINT` com BitBlt (`scripts/bench-startup.sh`, `RTERM_STARTUP_LOG=1`; antes das mudancas do M11B: mediana 92 a 99 ms). Latencia = `check-keys`/keyecho, `RTERM_LATENCY_LOG=1`, com o exe copiado para fora de `target/`. Throughput = `scripts/bench-flood.sh`: 100 MB gerados, um filho escreve em `CONOUT$`, o terminal faz o caminho inteiro (ConPTY, fila limitada, parser, pintura); a vazao de ponta a ponta e limitada pelo conhost do Wine (~20 MB/s; o nucleo sozinho faz 100 MB em 0,43 s). A segunda parte e uma enxurrada de 30 MB com um ping de mensagem a cada 5 ms e teclas por `SendInput`; "ocioso sem foco" e `scripts/bench-idle.sh` (CPU em ms do processo inteiro, desde a subida; `wm_systimer` sao mensagens do proprio Wine, nao do terminal). `scripts/check-ram.sh` compara o private e o working set liquido com a ultima linha `wine (janela vazia...)` desta tabela e falha com mais de 10% de aumento. Detalhes em `PROGRESS.md` ("M11 parte B").

\* Linha Windows real (2026-11-03, `Ambiente` = `Windows real (GitHub windows-latest)`): primeira medicao em Windows de verdade, CI run 41662689045 (`windows-verify`, `scripts\check-ram.ps1`, valores absolutos). Nao e comparavel com as linhas Wine. Veredito: working set acima do alvo de 10 MB e abaixo da falha de 20 MB (AVISO, regra de 2026-11-03); privado 2,2 MB, bem abaixo do alvo de 8 MB. E a referencia de +10% do `check-ram.ps1` no Windows real; uma linha nova so entra com `scripts\bench.ps1`.

| Data | Milestone | Commit | Ambiente | .exe (bytes) | Working set (KB) | Private (KB) | Startup | Latencia | Throughput |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2026-11-01 | M0 | 5966ac1 | wine | 262144 | 7756 | 1844 | n/a | n/a | n/a |
| 2026-11-01 | M3 | d06306e | wine (janela vazia: 22712 KB) | 453120 | 27012 | 9988 | n/a | n/a | n/a |
| 2026-11-01 | M4 | 0302f32 | wine (janela vazia: 23788 KB) | 471040 | 27964 | 9988 | n/a | mediana 1,8 ms / p95 2,3 ms tecla-pixel (keyecho, Wine+Xvfb, 104 amostras) | n/a |
| 2026-11-02 | M11A | f3c0b3d | wine (janela vazia: 23800 KB) | 593920 | 28020 | 10084 | n/a | n/a | nucleo puro (Linux, 120x30, 64 KiB/chunk): ASCII+CRLF 252 MB/s, SGR 124 MB/s, Unicode 145 MB/s, TUI 234 MB/s; 100 MB de texto em 0,42 s* |
| 2026-11-02 | M11B | 1d92ac5 | wine (janela vazia: 23540 KB) | 836096 | 30852 | 11784 | mediana 68 ms / p95 74 ms (main ao 1o WM_PAINT) | mediana 1.8 ms / p95 2.1 ms tecla-pixel (94 amostras) | 100 MB de ponta a ponta: 4508 ms no terminal (22.1 MB/s, limite do conhost do Wine), 285 pinturas, pico 30652 KB; digitando durante 30 MB: ping da UI p99 843 us, max 1010 us, espera maxima de tecla 2 ms; ocioso sem foco: run_ms=10043 cpu_ms=60 timers=0 wm_systimer=19 |
| 2026-11-03 | M10 | 67ffb0d | Windows real (GitHub windows-latest) | 980480 | 16388 | 2204 | n/a | n/a | n/a |
