@echo off
rem Demo (c): TUI com tela alternativa e posicionamento de cursor (tui.txt, gerado por gen.sh).
rem O ping mantem a janela aberta por 30 s sem imprimir nada. Ver dir.cmd sobre <CON >CON.
cmd.exe /c "chcp 65001 >nul & type %~dp0tui.txt & ping -n 30 127.0.0.1 >nul" <CON >CON 2>CON
