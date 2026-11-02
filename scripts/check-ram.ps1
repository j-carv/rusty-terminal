# Sobe o terminal (janela real), espera, le o working set e compara com o limite do milestone.
# Mede e imprime WorkingSetSize e PrivateUsage (PagefileUsage); o gate usa WorkingSetSize (a
# metrica do PLAN.md). Mesma regra de check-ram.sh, com uma diferenca: no Windows real o valor
# e ABSOLUTO (sem descontar a "janela vazia do Wine"; o limite de ram-limits.txt nao muda).
#
# Regressao > 10% contra a ultima linha com Ambiente "windows" do BENCHMARKS.md (private e working
# set absolutos), so no cenario padrao (1 aba ociosa). Uma subida legitima vira uma nova linha
# (scripts\bench.ps1), nunca um limite maior.
#
# Env: EXE, RAM_ARGS (padrao '--measure-ram 2000'), MILESTONE, RTERM_TARGET.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. "$PSScriptRoot\lib.ps1"

$exe = Get-RtermExe $root
# Argumentos do rterm.exe; milestones com janela trocam isto (RAM_ARGS) sem tocar no resto.
$ramArgs = if ($env:RAM_ARGS) { $env:RAM_ARGS } else { '--measure-ram 2000' }

$ms = Get-Milestone $root
$limitKb = Get-RamLimitKb $root $ms
if (-not $limitKb) { Write-Host "check-ram: sem limite para '$ms' em scripts/ram-limits.txt"; exit 1 }
$limitKb = [long]$limitKb
if (-not (Test-Path $exe)) { Write-Host "check-ram: $exe nao existe (rode o build release)"; exit 1 }

$run = Invoke-Rterm $exe $ramArgs $null
$out = ($run.Out -split "`r?`n" | Where-Object { $_ -match 'working_set_kb=' } | Select-Object -Last 1)
if (-not $out) { Write-Host "check-ram: nao foi possivel obter a medicao (codigo de saida: $($run.ExitCode), saida: '$($run.Out)', erro: '$($run.Err)')"; exit 1 }
$wsText = Get-Field $out 'working_set_kb'
$privText = Get-Field $out 'private_kb'
if (-not $wsText -or -not $privText) { Write-Host "check-ram: saida inesperada: '$out'"; exit 1 }
$ws = [long]$wsText
$priv = [long]$privText

Write-Host "check-ram: milestone=$ms working_set=${ws}KB private=${priv}KB limite=${limitKb}KB (gate: working_set absoluto)"
$status = 0
if ($ws -ge $limitKb) { $status = 1 }

$benchFile = "$root\BENCHMARKS.md"
if ($ramArgs -eq '--measure-ram 2000' -and (Test-Path $benchFile)) {
    $row = Get-Content $benchFile | Where-Object { $_ -match '^\| [0-9-]+ \| [^|]+ \| [^|]+ \| windows \|' } | Select-Object -Last 1
    if ($row) {
        $cols = $row -split '\|'
        $label = $cols[2].Trim()
        $bWs = ($cols[6] -replace '[^0-9]', '')
        $bPriv = ($cols[7] -replace '[^0-9]', '')
        if ($bWs -and $bPriv) {
            $bWs = [long]$bWs
            $bPriv = [long]$bPriv
            Write-Host "check-ram: contra a linha $label do BENCHMARKS.md (windows): working set ${ws}KB (era ${bWs}KB), private ${priv}KB (era ${bPriv}KB); falha acima de +10%"
            if ($priv -gt [math]::Floor($bPriv * 110 / 100) -or $ws -gt [math]::Floor($bWs * 110 / 100)) {
                Write-Host 'check-ram: REGRESSAO de RAM de mais de 10% contra a ultima linha windows em BENCHMARKS.md'
                $status = 1
            }
        }
    }
}
exit $status
