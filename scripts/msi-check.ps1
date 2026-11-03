# Conferencia estatica do instalador MSI, em PowerShell: a versao PowerShell de scripts\msi-check.py, sem
# wixl nem msiinfo (so o que da para ver no .wxs e nos scripts). Roda no verify.ps1 quando nao ha Python.
#   - GUIDs de componente bem formados e unicos, e diferentes do UpgradeCode; UpgradeCode igual ao de docs\INSTALL.md
#   - toda Source do installer\rusty.wxs esta no layout do pacote (a lista de scripts\package-release.ps1)
#   - a versao do MSI pela tabela de scripts\build-msi.ps1 (vetores de teste)
#   - nenhum script de build ou de pacote gera GUID
# Saida: uma linha por checagem; codigo 0 se tudo passar, 1 se alguma falhar.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$script:Failed = 0

function Check([string]$Name, [bool]$Ok, [string]$Detail = '') {
    if ($Ok) {
        Write-Host "PASS  $Name"
    } else {
        Write-Host "FAIL  $Name  $Detail"
        $script:Failed++
    }
}

$uuidPattern = '^\{?[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}\}?$'
$wxs = Get-Content -LiteralPath "$root\installer\rusty.wxs" -Raw
$upgrade = [regex]::Match($wxs, 'UpgradeCode="([^"]+)"').Groups[1].Value
Check 'wxs: UpgradeCode no formato de GUID' ($upgrade -match $uuidPattern) $upgrade
$installDoc = Get-Content -LiteralPath "$root\docs\INSTALL.md" -Raw
Check 'docs\INSTALL.md: traz o UpgradeCode do wxs' ($installDoc.Contains($upgrade)) "$upgrade ausente"
Check 'wxs: sem a propriedade ALLUSERS (instalacao por usuario)' (-not $wxs.Contains('Id="ALLUSERS"'))
Check 'wxs: nenhum Root="HKLM"' (-not $wxs.Contains('Root="HKLM"'))
Check 'wxs: nenhum Guid="*"' (-not $wxs.Contains('Guid="*"'))

$guids = @([regex]::Matches($wxs, 'Component Id="[^"]+" Guid="([^"]*)"') | ForEach-Object { $_.Groups[1].Value })
$bad = @($guids | Where-Object { $_ -notmatch $uuidPattern })
Check 'GUIDs: todo Component tem GUID bem formado' ($bad.Count -eq 0) ($bad -join ' ')
$dups = @($guids | Group-Object | Where-Object { $_.Count -gt 1 } | ForEach-Object { $_.Name })
Check 'GUIDs: unicos entre componentes e diferentes do UpgradeCode' ($dups.Count -eq 0 -and -not ($guids -contains $upgrade)) ($dups -join ' ')

# Fontes do .wxs contra o layout do pacote: a lista de package-release.ps1 mais as pastas copiadas inteiras.
$pkg = Get-Content -LiteralPath "$root\scripts\package-release.ps1" -Raw
$staged = @([regex]::Matches($pkg, ", '([^']+)'\)") | ForEach-Object { $_.Groups[1].Value.Replace('\', '/') })
$staged += 'VERSION.txt'
foreach ($sub in @('docs\mods-template', 'docs\mods-examples')) {
    Get-ChildItem -LiteralPath (Join-Path $root $sub) -Recurse -File | ForEach-Object {
        $staged += $_.FullName.Substring($root.Length + 1).Replace('\', '/')
    }
}
$sources = @([regex]::Matches($wxs, 'StageDir\)/([^"]+)') | ForEach-Object { $_.Groups[1].Value } | Sort-Object -Unique)
$missing = @($sources | Where-Object { $staged -notcontains $_ })
Check 'wxs: toda Source esta no layout do pacote' ($missing.Count -eq 0) ($missing -join ' ')
Check 'pacote: docs\mods-template copiado (exemplo hello)' ($pkg.Contains('mods-template'))

# As DLLs que o rterm.exe carrega ao lado de si: cada uma num componente, e o componente na feature Main.
$main = [regex]::Match($wxs, '<Feature Id="Main"[\s\S]*?</Feature>').Value
foreach ($dll in @('rusty-luau.dll', 'rusty_mods.dll', 'rusty_ui.dll')) {
    $m = [regex]::Match($wxs, '<Component Id="([^"]+)"[^>]*>\s*<File [^>]*Source="\$\(var\.StageDir\)/' + [regex]::Escape($dll) + '"')
    $cid = if ($m.Success) { $m.Groups[1].Value } else { '' }
    Check "DLLs: $dll na feature Main" ($cid -ne '' -and $main.Contains("<ComponentRef Id=""$cid"" />")) "componente: '$cid'"
}

# Versao do MSI: a tabela de build-msi.ps1 (o mesmo vetor que msi-check.py confere no build-msi.sh).
$vectors = @(
    @('0.1.0-alpha.1', '0.1.0.1'), @('0.1.0-alpha.2', '0.1.0.2'), @('0.1.0-alpha.99', '0.1.0.99'),
    @('0.1.0-beta.1', '0.1.0.101'), @('0.1.0-rc.1', '0.1.0.201'), @('0.1.0', '0.1.0.300')
)
foreach ($v in $vectors) {
    $got = [string](& "$PSScriptRoot\build-msi.ps1" -Version $v[0] -ProductVersionOnly)
    Check "versao MSI: $($v[0]) -> $($v[1])" ($got.Trim() -eq $v[1]) $got
}
foreach ($bad in @('0.1.0-alpha.0', '0.1.0-alpha.100', '1.2', 'v0.1.0-alpha.1')) {
    $refused = $false
    try {
        [void](& "$PSScriptRoot\build-msi.ps1" -Version $bad -ProductVersionOnly)
    } catch {
        $refused = $true
    }
    Check "versao MSI: $bad e recusada" $refused
}

# Nenhum script de build ou de pacote gera GUID.
foreach ($f in @('build-msi.ps1', 'package-release.ps1', 'build-msi.sh', 'package-release.sh')) {
    $body = Get-Content -LiteralPath "$PSScriptRoot\$f" -Raw
    Check "GUID: $f nao gera GUID" (-not ($body -match 'NewGuid|New-Guid|uuidgen|uuid4')) $f
}

Write-Host "msi-check (PowerShell): $($script:Failed) FAIL"
if ($script:Failed -gt 0) { exit 1 }
exit 0
