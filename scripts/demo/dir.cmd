@echo off
rem Demo (a): dir + echo com prompt. O cmd interno recebe os handles do console (<CON >CON 2>CON):
rem sob Wine 9 o filho de um pseudo console herda os handles do pai (BLOCKED.md), entao sem isso
rem nada do que ele imprime chegaria ao terminal. Em Windows real o redirecionamento e inocuo.
cmd.exe /k "chcp 65001 >nul & prompt $P$G & cd /d %~dp0..\.. & ver & dir /w & echo Hello from rterm" <CON >CON 2>CON
