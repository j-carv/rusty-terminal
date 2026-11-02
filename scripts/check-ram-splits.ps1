# RAM de 4 abas x 2 splits (PLAN.md, M8: < 25 MB). Abre a janela real com oito sessoes ociosas
# (`--tab` abre as abas, `--split` divide cada uma) e compara o working set (absoluto no Windows)
# com o limite da chave M8-splits de scripts\ram-limits.txt. Fora do gate (verify mede so 1 aba).
$ErrorActionPreference = 'Stop'
$env:MILESTONE = 'M8-splits'
$argsText = '--measure-ram 5000 --cmd cmd.exe --split right=cmd.exe'
foreach ($i in 1..3) { $argsText += ' --tab cmd.exe --split right=cmd.exe' }
$env:RAM_ARGS = $argsText
& "$PSScriptRoot\check-ram.ps1"
exit $LASTEXITCODE
