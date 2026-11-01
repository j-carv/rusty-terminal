@echo off
rem Demo (b): cores, estilos, CJK e emoji (colors.txt, gerado por gen.sh). Ver dir.cmd sobre <CON >CON.
cmd.exe /k "chcp 65001 >nul & type %~dp0colors.txt" <CON >CON 2>CON
