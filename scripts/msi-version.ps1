# Versao do MSI (a.b.c.d) a partir da versao semver. Tabela unica do lado PowerShell: a mesma de scripts\build-msi.sh
# (cabecalho), conferida por scripts\msi-check.ps1 e scripts\msi-check.py. Carregado por scripts\build-msi.ps1 e
# scripts\msi-check.ps1 com ". $PSScriptRoot\msi-version.ps1". Nao gera GUID nem chama outro programa.
#   X.Y.Z           -> X.Y.Z.300
#   X.Y.Z-alpha.k   -> X.Y.Z.k          (k de 1 a 99)
#   X.Y.Z-beta.k    -> X.Y.Z.(100+k)    (k de 1 a 99)
#   X.Y.Z-rc.k      -> X.Y.Z.(200+k)    (k de 1 a 99)
# Lanca erro (throw) para formatos fora da tabela.
function Get-MsiProductVersion([string]$Ver) {
    if ($Ver -match '^(\d+\.\d+\.\d+)$') {
        return "$($Matches[1]).300"
    }
    if ($Ver -match '^(\d+\.\d+\.\d+)-(alpha|beta|rc)\.(\d+)$') {
        $base = $Matches[1]
        $kind = $Matches[2]
        $k = [int]$Matches[3]
        if ($k -lt 1 -or $k -gt 99) { throw "build-msi: numero de pre-release fora de 1..99 em $Ver" }
        if ($kind -eq 'alpha') { $n = $k }
        elseif ($kind -eq 'beta') { $n = 100 + $k }
        else { $n = 200 + $k }
        return "$base.$n"
    }
    throw "build-msi: versao invalida: $Ver (formato X.Y.Z ou X.Y.Z-alpha.N / -beta.N / -rc.N)"
}
