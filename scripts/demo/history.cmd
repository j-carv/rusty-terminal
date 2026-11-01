@echo off
rem Demo for m4-cmd-history.png: cmd.exe with a few typed commands, recalled with the Up arrow.
rem <CON >CON 2>CON gives the inner cmd the console handles (a pseudo-console child inherits the
rem parent's std handles under Wine 9, BLOCKED.md); on real Windows it is harmless.
cmd.exe /k "chcp 65001 >nul & prompt rterm$G & echo rterm keyboard demo (keys sent with SendInput)" <CON >CON 2>CON
