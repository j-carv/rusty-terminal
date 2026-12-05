# Funcoes compartilhadas pelos scripts .ps1 (equivalente de scripts/lib.sh; nao executar direto).
# Uso:  . "$PSScriptRoot\lib.ps1"
#
# Compativel com Windows PowerShell 5.1 e pwsh 7: sem ternario, sem ??, sem &&/||, so ASCII
# (o 5.1 le arquivos sem BOM como ANSI). Nenhuma funcao depende de $PSScriptRoot: quem chama
# passa a raiz do repositorio.

# Milestone atual: variavel MILESTONE ou a linha "**Milestone atual:** Mx" do PROGRESS.md.
function Get-Milestone([string]$Root) {
    if ($env:MILESTONE) { return $env:MILESTONE }
    $m = Select-String -Path "$Root\PROGRESS.md" -Pattern '^\*\*Milestone atual:\*\*\s*(M\d+)' | Select-Object -First 1
    if ($m) { return $m.Matches[0].Groups[1].Value }
    return ''
}

# Limites de RAM do milestone dado, de scripts/ram-limits.txt: alvo_ws falha_ws alvo_priv falha_priv
# (so os que a linha tiver, como strings); nada se o milestone nao tiver linha. Quem chama usa @(...) para
# receber sempre um array (um unico campo sairia desembrulhado). Ver o cabecalho do arquivo.
function Get-RamLimitFields([string]$Root, [string]$Milestone) {
    foreach ($line in Get-Content "$Root\scripts\ram-limits.txt") {
        if ($line -match '^\s*#') { continue }
        $f = @($line -split '\s+' | Where-Object { $_ })
        if ($f.Count -ge 2 -and $f[0] -eq $Milestone) { return @($f[1..($f.Count - 1)]) }
    }
    return @()
}

# Build de release (cargo build --release mais os argumentos dados): com --target nos argumentos, a
# biblioteca padrao e recompilada junto (-Zbuild-std, componente rust-src do rust-toolchain.toml) sem
# o recurso "backtrace", que o Rusty nao usa e que pesa ~140 KB em cada binario. RUSTC_BOOTSTRAP=1
# libera a opcao -Z no toolchain estavel fixado e vale so para este comando. Sem --target (alvo do
# host) o build e o comum: o -Zbuild-std exige o alvo explicito. Equivalente de cargo_release (lib.sh).
function Invoke-CargoRelease {
    $rest = @($args)
    $std = @()
    if ($rest -contains '--target') {
        $std = @('-Zbuild-std=std,panic_abort', '-Zbuild-std-features=panic-unwind')
        $env:RUSTC_BOOTSTRAP = '1'
    }
    cargo build --release @std @rest
    $code = $LASTEXITCODE
    if ($env:RUSTC_BOOTSTRAP) { Remove-Item Env:\RUSTC_BOOTSTRAP }
    $global:LASTEXITCODE = $code
}

# Pasta de saida do cargo: target\release (alvo padrao do host) ou target\<alvo>\release quando
# RTERM_TARGET esta definido (ex.: x86_64-pc-windows-gnu).
function Get-ReleaseDir([string]$Root) {
    if ($env:RTERM_TARGET) { return "$Root\target\$($env:RTERM_TARGET)\release" }
    return "$Root\target\release"
}

# Caminho do rterm.exe de release: variavel EXE ou o padrao de Get-ReleaseDir.
function Get-RtermExe([string]$Root) {
    if ($env:EXE) { return $env:EXE }
    return "$(Get-ReleaseDir $Root)\rterm.exe"
}

# Roda o rterm.exe com os argumentos (uma unica string, ja com as aspas que a linha de comando
# precisa), espera terminar (no maximo $TimeoutMs) e devolve ExitCode, Out e Err. O release usa o
# subsistema GUI, entao a saida so existe pelos pipes de redirecionamento. Variaveis de ambiente de
# $EnvVars (hashtable) valem so para este processo filho.
#
# O stdin tambem e um pipe que NUNCA e fechado, como wine_with_open_stdin (lib.sh): o filho do pseudo
# console herda os handles padrao do pai (BLOCKED.md, M1). Com stdin em EOF o cmd.exe sai na hora, o
# rterm fecha a janela antes da medicao e nada e impresso (CI real, run 41531726818: so o banner do cmd
# no stdout, em ~0,3 s). Lido com ReadToEndAsync: um pipe cheio nao trava o filho.
function Invoke-Rterm([string]$Exe, [string]$Arguments, [hashtable]$EnvVars, [int]$TimeoutMs = 120000) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.Arguments = $Arguments
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    if ($EnvVars) {
        foreach ($k in $EnvVars.Keys) { $psi.EnvironmentVariables[$k] = [string]$EnvVars[$k] }
    }
    $p = [System.Diagnostics.Process]::Start($psi)
    $outTask = $p.StandardOutput.ReadToEndAsync()
    $errTask = $p.StandardError.ReadToEndAsync()
    $exited = $p.WaitForExit($TimeoutMs)
    if (-not $exited) {
        try { $p.Kill() } catch { }
        [void]$p.WaitForExit(5000)
    }
    $out = ''
    $err = ''
    if ($outTask.Wait(5000)) { $out = $outTask.Result }
    if ($errTask.Wait(5000)) { $err = $errTask.Result }
    $code = -1
    if ($exited) { $code = $p.ExitCode }
    return New-Object psobject -Property @{ ExitCode = $code; Out = $out; Err = $err }
}

# Extrai o campo "nome=N" (so digitos) de um texto; '' se nao houver.
function Get-Field([string]$Text, [string]$Name) {
    $m = [regex]::Match($Text, "$Name=(\d+)")
    if ($m.Success) { return $m.Groups[1].Value }
    return ''
}

# Mediana (media dos dois do meio, truncada) e p95 (indice teto de 0,95*n) de uma lista de numeros.
# Devolve um objeto com Median, P95, Min e Count; Count 0 se a lista estiver vazia.
function Get-Stats($Values) {
    $v = @($Values | Where-Object { $null -ne $_ } | Sort-Object { [double]$_ })
    $n = $v.Count
    if ($n -eq 0) { return New-Object psobject -Property @{ Median = 'n/a'; P95 = 'n/a'; Min = 'n/a'; Count = 0 } }
    if ($n % 2 -eq 1) { $med = [double]$v[($n - 1) / 2] }
    else { $med = ([double]$v[$n / 2 - 1] + [double]$v[$n / 2]) / 2 }
    $i = [int][math]::Floor(0.95 * $n + 0.999999)
    if ($i -lt 1) { $i = 1 }
    if ($i -gt $n) { $i = $n }
    return New-Object psobject -Property @{
        Median = [long][math]::Floor($med); P95 = [long]$v[$i - 1]; Min = [long]$v[0]; Count = $n
    }
}

# Roda o corpo com todos os fluxos de saida indo para $Log; devolve $true se o ultimo programa
# nativo terminou com codigo 0 e nada foi lancado (throw).
function Invoke-Logged([string]$Log, [scriptblock]$Body) {
    $global:LASTEXITCODE = 0
    '' | Out-File -FilePath $Log -Encoding utf8
    $saved = $ErrorActionPreference
    # Continue: no 5.1 a saida de erro de um programa nativo vira ErrorRecord e 'Stop' abortaria.
    $ErrorActionPreference = 'Continue'
    $ok = $true
    try {
        & $Body *>&1 | ForEach-Object { "$_" } | Out-File -FilePath $Log -Encoding utf8
        if ($LASTEXITCODE -ne 0) { $ok = $false }
    } catch {
        "$_" | Out-File -FilePath $Log -Append -Encoding utf8
        $ok = $false
    } finally {
        $ErrorActionPreference = $saved
    }
    return $ok
}

# Linhas que dizem a causa de uma falha num log de passo: testes que falharam, panicos, erros do
# compilador, assercoes, cabecalhos "failures:" e blocos "---- nome stdout ----". Devolve no maximo
# $Max linhas; a linha seguinte de um "panicked at" (a mensagem) vem junto.
$global:RtermDiagPattern = 'test .* \.\.\. FAILED|panicked at|^error(\[|:)|FAILED|failures:|---- .* ----|assertion'
function Get-DiagnosticLines($Lines, [int]$Max) {
    $out = New-Object System.Collections.ArrayList
    for ($i = 0; $i -lt $Lines.Count -and $out.Count -lt $Max; $i++) {
        $l = [string]$Lines[$i]
        if ($l -cmatch $global:RtermDiagPattern) {
            [void]$out.Add($l)
            if ($l -match 'panicked at' -and ($i + 1) -lt $Lines.Count -and $out.Count -lt $Max) {
                $i++
                [void]$out.Add([string]$Lines[$i])
            }
        }
    }
    return $out
}

# Nomes dos testes que falharam no log (linhas "test nome ... FAILED" e blocos "---- nome stdout ----").
function Get-FailedTestNames($Lines) {
    $names = New-Object System.Collections.ArrayList
    foreach ($l in $Lines) {
        $s = [string]$l
        if ($s -match '^test (.+?) \.\.\. FAILED') { [void]$names.Add($matches[1]) }
        elseif ($s -match '^---- (.+) stdout ----') { [void]$names.Add($matches[1]) }
    }
    return @($names | Select-Object -Unique)
}

# Diagnostico de um passo que falhou, no proprio log do CI (o artefato nem sempre e baixavel): as
# ultimas 60 linhas do log; as linhas de causa (Get-DiagnosticLines, ate 250) e os nomes dos testes
# que falharam. Linhas de diagnostico ganham o prefixo "DIAG| " e os nomes "FAILED TEST| ", para grep.
function Write-StepDiagnostics([string]$Log) {
    $lines = @()
    if (Test-Path -LiteralPath $Log) { $lines = @(Get-Content -LiteralPath $Log) }
    Write-Host "        --- ultimas 60 linhas de $Log"
    $lines | Select-Object -Last 60 | ForEach-Object { Write-Host "        $_" }
    $names = @(Get-FailedTestNames $lines)
    foreach ($n in ($names | Select-Object -First 200)) { Write-Host "FAILED TEST| $n" }
    if ($names.Count -gt 200) { Write-Host "FAILED TEST| ... (mais $($names.Count - 200))" }
    $diag = @(Get-DiagnosticLines $lines 250)
    Write-Host "DIAG| --- linhas de causa ($($diag.Count), maximo 250) de $Log"
    foreach ($d in $diag) { Write-Host "DIAG| $d" }
}

# Roda um passo do gate: a saida vai para $global:RtermLogDir\<nome>.log; PASS/FAIL e impresso; os
# nomes que falham ficam em $global:RtermFailed. Os passos "check-*" tem o log mostrado mesmo no
# sucesso (resumos uteis). Na falha, Write-StepDiagnostics mostra o diagnostico. Defina antes
# $global:RtermLogDir e $global:RtermFailed = @().
function Invoke-Step([string]$Name, [scriptblock]$Body) {
    $log = Join-Path $global:RtermLogDir "$Name.log"
    $ok = Invoke-Logged $log $Body
    if ($ok) {
        Write-Host "PASS  $Name"
        if ($Name -like 'check-*') { Get-Content $log | ForEach-Object { Write-Host "        $_" } }
    } else {
        Write-Host "FAIL  $Name  (log: $log)"
        Write-StepDiagnostics $log
        $global:RtermFailed += $Name
    }
}

# Falha o passo (codigo != 0) quando o ultimo programa nativo falhou. Uso: cargo build; Assert-Native 'cargo build'
function Assert-Native([string]$What) {
    if ($LASTEXITCODE -ne 0) { throw "$What falhou (codigo $LASTEXITCODE)" }
}
