# Sobe o terminal (janela real), espera, le o working set e a memoria privada e compara com os limites do
# milestone (scripts/ram-limits.txt). Windows real: os valores sao ABSOLUTOS (sem descontar a "janela vazia
# do Wine"). Mede e imprime WorkingSetSize e PrivateUsage (PagefileUsage).
#
# Veredito (regra aprovada pelo usuario em 2026-11-03, CLAUDE.md, "Ajuste aprovado"):
#   OK      ate o alvo;
#   AVISO   acima do alvo e ate a falha: sai com 0 (o gate passa), e o log mostra o aviso;
#   FALHA   acima da falha: sai com 1.
# Working set: alvo e falha nas colunas 2 e 3 de ram-limits.txt (10 MB e 20 MB). Memoria privada
# (PagefileUsage), o indicador principal de leveza: colunas 4 e 5 (alvo 8 MB, falha 16 MB).
# Por que o working set tem so aviso: DLLs do sistema compartilhadas (user32, gdi32, ...) contam no working
# set de qualquer processo com janela; a privada e o que o terminal aloca de fato.
#
# Regressao > 10% contra a ultima linha com Ambiente "windows" do BENCHMARKS.md (working set e private
# absolutos), so no cenario padrao (1 aba ociosa). Vira AVISO, nao FALHA: a referencia e uma medicao so.
# Uma subida legitima vira uma nova linha (scripts\bench.ps1), nunca um limite maior.
#
# Env: EXE, RAM_ARGS (padrao '--measure-ram 2000'), MILESTONE, RTERM_TARGET.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. "$PSScriptRoot\lib.ps1"

# 0 = OK (ate o alvo), 1 = AVISO (acima do alvo, ate a falha), 2 = FALHA (acima da falha).
function Get-RamLevel([long]$Valor, [long]$Alvo, [long]$Falha) {
    if ($Valor -gt $Falha) { return 2 }
    if ($Valor -gt $Alvo) { return 1 }
    return 0
}

$exe = Get-RtermExe $root
# Argumentos do rterm.exe; milestones com janela trocam isto (RAM_ARGS) sem tocar no resto.
$ramArgs = if ($env:RAM_ARGS) { $env:RAM_ARGS } else { '--measure-ram 2000' }

$ms = Get-Milestone $root
# @(...): com uma so coluna o PowerShell desembrulha o array (M8-splits); sem linha, o array fica vazio.
$lim = @(Get-RamLimitFields $root $ms)
if ($lim.Count -eq 0) { Write-Host "check-ram: sem limite para '$ms' em scripts/ram-limits.txt"; exit 1 }
$alvoWs = [long]$lim[0]
# Sem as colunas de falha (M8-splits), a falha e o proprio alvo: acima dele, FALHA.
$falhaWs = $alvoWs
$alvoPriv = $null
$falhaPriv = $null
if ($lim.Count -ge 4) {
    $falhaWs = [long]$lim[1]
    $alvoPriv = [long]$lim[2]
    $falhaPriv = [long]$lim[3]
}
if (-not (Test-Path $exe)) { Write-Host "check-ram: $exe nao existe (rode o build release)"; exit 1 }

$run = Invoke-Rterm $exe $ramArgs $null
$out = ($run.Out -split "`r?`n" | Where-Object { $_ -match 'working_set_kb=' } | Select-Object -Last 1)
if (-not $out) { Write-Host "check-ram: nao foi possivel obter a medicao (codigo de saida: $($run.ExitCode), saida: '$($run.Out)', erro: '$($run.Err)')"; exit 1 }
$wsText = Get-Field $out 'working_set_kb'
$privText = Get-Field $out 'private_kb'
if (-not $wsText -or -not $privText) { Write-Host "check-ram: saida inesperada: '$out'"; exit 1 }
$ws = [long]$wsText
$priv = [long]$privText

$nivelWs = Get-RamLevel $ws $alvoWs $falhaWs
$nivel = $nivelWs
$nivelPriv = 0
if ($null -ne $alvoPriv) {
    $nivelPriv = Get-RamLevel $priv $alvoPriv $falhaPriv
    if ($nivelPriv -gt $nivel) { $nivel = $nivelPriv }
}

$regressao = ''
$benchFile = "$root\BENCHMARKS.md"
if ($ramArgs -eq '--measure-ram 2000' -and (Test-Path $benchFile)) {
    $row = Get-Content $benchFile | Where-Object { $_ -match '^\| [0-9-]+ \| [^|]+ \| [^|]+ \| windows[^|]*\|' } | Select-Object -Last 1
    if ($row) {
        $cols = $row -split '\|'
        $label = $cols[2].Trim()
        $bWs = ($cols[6] -replace '[^0-9]', '')
        $bPriv = ($cols[7] -replace '[^0-9]', '')
        if ($bWs -and $bPriv) {
            $bWs = [long]$bWs
            $bPriv = [long]$bPriv
            Write-Host "check-ram: contra a linha $label do BENCHMARKS.md (windows): working set ${ws}KB (era ${bWs}KB), private ${priv}KB (era ${bPriv}KB); aviso acima de +10%"
            if ($priv -gt [math]::Floor($bPriv * 110 / 100) -or $ws -gt [math]::Floor($bWs * 110 / 100)) {
                $regressao = 'REGRESSAO de RAM de mais de 10% contra a ultima linha windows em BENCHMARKS.md'
                if ($nivel -lt 1) { $nivel = 1 }
            }
        }
    }
}

$nomes = @('OK', 'AVISO', 'FALHA')
Write-Host "check-ram: milestone=$ms working_set=${ws}KB private=${priv}KB (alvo ${alvoWs}KB, falha ${falhaWs}KB) -> $($nomes[$nivel])"
Write-Host "check-ram: working set ${ws}KB: alvo ${alvoWs}KB, falha ${falhaWs}KB -> $($nomes[$nivelWs])"
if ($null -ne $alvoPriv) {
    Write-Host "check-ram: privado ${priv}KB: alvo ${alvoPriv}KB, falha ${falhaPriv}KB -> $($nomes[$nivelPriv])"
}
if ($regressao) { Write-Host "check-ram: $regressao" }

if ($nivel -ge 2) { exit 1 }
exit 0
