# rusty-init.ps1 - Rusty shell integration for PowerShell 7 and Windows PowerShell 5.1.
#
# Enable it from $PROFILE with either of:
#   Invoke-Expression (& rusty-prompt init pwsh | Out-String)
#   . "<folder>\rusty-init.ps1"
#
# It prints nothing when it loads. Every feature has an opt-out environment variable (set it before
# loading): RUSTY_PROMPT_DISABLE=1 (everything), RUSTY_NO_PROMPT=1 (keep your own prompt),
# RUSTY_NO_MARKS=1 (no OSC 133 / 7 / 9;9 sequences), RUSTY_NO_PSREADLINE=1, RUSTY_NO_Z=1,
# RUSTY_NO_ALIASES=1 (.., ..., ll, la, mkcd), RUSTY_NO_UTF8=1 (leave the console encoding alone),
# RUSTY_NO_CONFIG=1 (no rconfig and no /config).
# Opt-ins: RUSTY_PROMPT_TRANSIENT=1 (collapse old prompts), RUSTY_UNIX=1 (load the Unix commands
# script; RUSTY_UNIX_SCRIPT=<path> says where it is), RUSTY_PROMPT_DEBUG=1 (show rusty-prompt's stderr).
# Set by Rusty: RUSTY_SUGGEST=1 (the terminal lists the command suggestions, so PSReadLine's own stay off).
#
# Shell integration sequences written by the prompt (all end with BEL, 0x07):
#   OSC 133;A  prompt start        OSC 133;B  prompt end / command input start
#   OSC 133;C  command output start (written after Enter)
#   OSC 133;D;<exit code>  command finished
#   OSC 9;9;"<path>"  current directory (ConEmu / Windows Terminal)
#   OSC 7;file://<host>/<path>  current directory (URL form)
#
# This file is ASCII only on purpose: Windows PowerShell 5.1 reads BOM-less files as ANSI.

if ($env:RUSTY_PROMPT_DISABLE -eq '1') { return }

if ($null -eq (Get-Variable -Name RustyPromptExe -Scope Global -ErrorAction SilentlyContinue)) { $global:RustyPromptExe = 'rusty-prompt' }

# The folder this file was loaded from (empty when it came through Invoke-Expression): rconfig looks for
# rusty-config.exe in the install folder above it.
$__rustyShellDir = ''
try { if ($PSScriptRoot) { $__rustyShellDir = [string]$PSScriptRoot } } catch { }

& {
    Set-StrictMode -Version 2.0

    # State shared by the functions below. Names start with __Rusty so they stay out of the way.
    $global:__RustyState = @{
        First         = $true
        LastHistoryId = -1
        LastExit      = 0
        LastZ         = ''
        Transient     = $false
        Marks         = ($env:RUSTY_NO_MARKS -ne '1')
        Z             = ($env:RUSTY_NO_Z -ne '1')
        Debug         = ($env:RUSTY_PROMPT_DEBUG -eq '1')
        Failed        = $false
        ReadLineStatus = $false
        ShellDir      = $__rustyShellDir
        CanTransient  = $false
    }

    if ($env:RUSTY_NO_UTF8 -ne '1') {
        try {
            [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
            $global:OutputEncoding = [Console]::OutputEncoding
        } catch { }
    }

    # ---- shell integration helpers ---------------------------------------------------------

    function global:__Rusty_Osc([string]$Body) {
        return ([string][char]27 + ']' + $Body + [string][char]7)
    }

    # Percent-encodes a path for OSC 7 (UTF-8 bytes; unreserved characters, '/' and ':' stay).
    function global:__Rusty_UrlPath([string]$Path) {
        Set-StrictMode -Version 2.0
        $sb = New-Object System.Text.StringBuilder
        foreach ($b in [System.Text.Encoding]::UTF8.GetBytes($Path.Replace('\', '/'))) {
            $c = [char]$b
            $plain = ($b -ge 48 -and $b -le 57) -or ($b -ge 65 -and $b -le 90) -or ($b -ge 97 -and $b -le 122) -or ('-._~/:'.IndexOf($c) -ge 0)
            if ($plain) { [void]$sb.Append($c) } else { [void]$sb.AppendFormat('%{0:X2}', $b) }
        }
        return $sb.ToString()
    }

    function global:__Rusty_CwdMarks([string]$Cwd) {
        Set-StrictMode -Version 2.0
        $marks = __Rusty_Osc ('9;9;"' + $Cwd + '"')
        $hostName = $env:COMPUTERNAME
        if (-not $hostName) { $hostName = [Environment]::MachineName }
        if ($Cwd -match '^[A-Za-z]:') {
            $marks += __Rusty_Osc ('7;file://' + $hostName + '/' + (__Rusty_UrlPath $Cwd))
        } elseif ($Cwd.StartsWith('/')) {
            $marks += __Rusty_Osc ('7;file://' + $hostName + (__Rusty_UrlPath $Cwd))
        }
        return $marks
    }

    # ---- the prompt ---------------------------------------------------------------------------

    function global:__Rusty_Fallback {
        return ('PS ' + $executionContext.SessionState.Path.CurrentLocation + '> ')
    }

    if ($env:RUSTY_NO_PROMPT -ne '1') {
        function global:prompt {
            $lastOk = $?
            $lastNative = Get-Variable -Name LASTEXITCODE -Scope Global -ValueOnly -ErrorAction SilentlyContinue
            Set-StrictMode -Version 2.0
            $st = $global:__RustyState
            if ($st.Failed) { return (__Rusty_Fallback) }

            $code = 0
            if (-not $lastOk) {
                $code = 1
                if (($null -ne $lastNative) -and ($lastNative -ne 0)) { $code = [int]$lastNative }
            }

            # A new history entry means a command ran since the previous prompt.
            $ran = $false
            $durationMs = $null
            $entry = Get-History -Count 1 -ErrorAction SilentlyContinue
            if ($entry -and ($entry.Id -ne $st.LastHistoryId)) {
                $ran = $true
                $st.LastHistoryId = $entry.Id
                $durationMs = [int64]($entry.EndExecutionTime - $entry.StartExecutionTime).TotalMilliseconds
            }
            if ($ran) { $st.LastExit = $code } else { $code = $st.LastExit }

            $location = $executionContext.SessionState.Path.CurrentLocation
            $isFileSystem = ($location.Provider.Name -eq 'FileSystem')
            $cwd = $location.ProviderPath
            if (-not $isFileSystem) { $cwd = $location.Path }
            $cwd = $cwd.Replace('\', '/')

            $width = 0
            try { $width = [int]$Host.UI.RawUI.WindowSize.Width } catch { }

            $argv = @('print', '--shell', 'pwsh', '--status', [string]$code, '--cwd', $cwd)
            if ($width -gt 0) { $argv += @('--width', [string]$width) }
            if ($st.Transient) {
                $argv = @('print', '--shell', 'pwsh', '--status', [string]$st.LastExit, '--transient')
            } else {
                $argv += @('--jobs', [string]@(Get-Job -State Running -ErrorAction SilentlyContinue).Count)
                if ($null -ne $durationMs) { $argv += @('--duration-ms', [string]$durationMs) }
                if ($st.First) { $argv += '--first' }
                if (-not $isFileSystem) { $argv += '--no-git' }
                if ($st.Z -and $isFileSystem -and ($cwd -ne $st.LastZ)) { $argv += '--zadd' }
            }

            $text = $null
            try {
                if ($st.Debug) { $text = (& $global:RustyPromptExe @argv) -join "`n" }
                else { $text = (& $global:RustyPromptExe @argv 2>$null) -join "`n" }
            } catch { $text = $null }
            if ($null -ne $lastNative) { $global:LASTEXITCODE = $lastNative }
            if (-not $text) {
                $st.Failed = $true
                return (__Rusty_Fallback)
            }
            if ($st.Transient) { return $text }

            if ($st.Z -and $isFileSystem) { $st.LastZ = $cwd }
            $out = ''
            if ($st.Marks) {
                if ($ran) { $out += __Rusty_Osc ('133;D;' + $code) }
                $out += __Rusty_Osc '133;A'
                $out += __Rusty_CwdMarks $cwd
            }
            $out += $text
            if ($st.Marks) { $out += __Rusty_Osc '133;B' }
            $st.First = $false
            return $out
        }
    }

    # ---- OSC 133;C: written when Enter is pressed, before the command output ---------------------

    if (($env:RUSTY_NO_MARKS -ne '1') -and ($env:RUSTY_NO_PSREADLINE -ne '1') -and ('Microsoft.PowerShell.PSConsoleReadLine' -as [type])) {
        # ReadLine takes the status of the last command only from PSReadLine 2.2 on. Asking for that overload by
        # its types matters: PSReadLine 2.1 has ReadLine(runspace, engine, CancellationToken) instead, and
        # PowerShell turns a boolean third argument into CancellationToken(canceled = $true), a read that
        # returns at once with an empty line, so the prompt would repeat forever on its own.
        $withStatus = [type[]]@([System.Management.Automation.Runspaces.Runspace], [System.Management.Automation.EngineIntrinsics], [System.Nullable[bool]])
        $global:__RustyState.ReadLineStatus = ($null -ne [Microsoft.PowerShell.PSConsoleReadLine].GetMethod('ReadLine', $withStatus))
        function global:PSConsoleHostReadLine {
            $lastOk = $?
            Set-StrictMode -Version 2.0
            $line = $null
            if ($global:__RustyState.ReadLineStatus) {
                $line = [Microsoft.PowerShell.PSConsoleReadLine]::ReadLine($Host.Runspace, $ExecutionContext, [System.Nullable[bool]]$lastOk)
            } else {
                $line = [Microsoft.PowerShell.PSConsoleReadLine]::ReadLine($Host.Runspace, $ExecutionContext)
            }
            [Console]::Write((__Rusty_Osc '133;C'))
            return $line
        }
    }

    # ---- PSReadLine: colours, prediction, key bindings ------------------------------------------

    if ($env:RUSTY_NO_PSREADLINE -ne '1') {
        try {
            if (-not (Get-Module -Name PSReadLine)) { Import-Module -Name PSReadLine -ErrorAction Stop }
        } catch { }
        if (Get-Module -Name PSReadLine) {
            $esc = [string][char]27
            $rgb = { param($r, $g, $b) $esc + '[38;2;' + $r + ';' + $g + ';' + $b + 'm' }
            # Rusty Dark: text #D7DAE0, muted #8B93A1, accent #E8743B.
            $colors = [ordered]@{
                Command          = (& $rgb 123 201 111)
                Comment          = (& $rgb 139 147 161)
                ContinuationPrompt = (& $rgb 139 147 161)
                Default          = (& $rgb 215 218 224)
                Emphasis         = (& $rgb 232 116 59)
                Error            = (& $rgb 229 83 75)
                InlinePrediction = (& $rgb 98 106 120)
                Keyword          = (& $rgb 199 146 234)
                Member           = (& $rgb 215 218 224)
                Number           = (& $rgb 233 180 76)
                Operator         = (& $rgb 139 147 161)
                Parameter        = (& $rgb 108 182 255)
                String           = (& $rgb 217 160 102)
                Type             = (& $rgb 108 182 255)
                Variable         = (& $rgb 184 191 204)
            }
            foreach ($name in $colors.Keys) {
                try { Set-PSReadLineOption -Colors @{ $name = $colors[$name] } } catch { }
            }
            try { Set-PSReadLineOption -BellStyle None } catch { }
            try { Set-PSReadLineOption -HistoryNoDuplicates:$true } catch { }
            try { Set-PSReadLineOption -ContinuationPrompt '.. ' } catch { }
            if ($env:RUSTY_SUGGEST -eq '1') {
                # Rusty lists the suggestions itself (`[shell] suggestions`): one list, not two.
                try { Set-PSReadLineOption -PredictionSource None } catch { }
            } else {
                try { Set-PSReadLineOption -PredictionSource HistoryAndPlugin } catch {
                    try { Set-PSReadLineOption -PredictionSource History } catch { }
                }
                try { Set-PSReadLineOption -PredictionViewStyle ListView } catch { }
            }

            # Up and Down walk the history of what starts like the text already typed (all of it when
            # the line is empty). Works on every PSReadLine, also the 2.0 of Windows PowerShell 5.1,
            # which has no predictions.
            try { Set-PSReadLineOption -HistorySearchCursorMovesToEnd:$true } catch { }

            $keys = @(
                @('UpArrow', 'HistorySearchBackward'),
                @('DownArrow', 'HistorySearchForward'),
                @('Tab', 'MenuComplete'),
                @('Ctrl+r', 'ReverseSearchHistory'),
                @('Ctrl+s', 'ForwardSearchHistory'),
                @('Ctrl+Backspace', 'BackwardKillWord'),
                @('Ctrl+Delete', 'KillWord'),
                @('Ctrl+d', 'DeleteCharOrExit')
            )
            foreach ($k in $keys) {
                try { Set-PSReadLineKeyHandler -Chord $k[0] -Function $k[1] } catch { }
            }

            if (($env:RUSTY_PROMPT_TRANSIENT -eq '1') -and ('Microsoft.PowerShell.PSConsoleReadLine' -as [type]) -and
                ([Microsoft.PowerShell.PSConsoleReadLine].GetMethod('InvokePrompt'))) {
                $global:__RustyState.CanTransient = $true
            }

            # Enter: "/config" typed alone becomes rconfig (PowerShell reads a name with a slash as a path, so a
            # function cannot answer to it); with RUSTY_PROMPT_TRANSIENT=1 the finished prompt also collapses.
            if (($env:RUSTY_NO_CONFIG -ne '1') -or $global:__RustyState.CanTransient) {
                Set-PSReadLineKeyHandler -Chord Enter -ScriptBlock {
                    $line = $null
                    $cursor = $null
                    [Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState([ref]$line, [ref]$cursor)
                    if (($env:RUSTY_NO_CONFIG -ne '1') -and ($line.Trim() -eq '/config')) {
                        [Microsoft.PowerShell.PSConsoleReadLine]::RevertLine()
                        [Microsoft.PowerShell.PSConsoleReadLine]::Insert('rconfig')
                    }
                    if ($global:__RustyState.CanTransient) {
                        $global:__RustyState.Transient = $true
                        try { [Microsoft.PowerShell.PSConsoleReadLine]::InvokePrompt() } catch { }
                        $global:__RustyState.Transient = $false
                    }
                    [Microsoft.PowerShell.PSConsoleReadLine]::AcceptLine()
                }
            }
        }
    }

    # ---- rhistory: suggestions from the history as you type ---------------------------------------

    # The list of suggestions needs PSReadLine 2.2 or newer; Windows PowerShell 5.1 comes with 2.0. Nothing is
    # downloaded unless the user runs this.
    if ($env:RUSTY_NO_PSREADLINE -ne '1') {
        function global:rhistory {
            if ($env:RUSTY_SUGGEST -eq '1') {
                'Rusty lists the commands you already used while you type: Down and Up choose, Tab takes the chosen one, Right takes the dimmed text, Enter runs, Esc closes. Nothing to install. To turn it off: Ctrl+, > Shell > Command suggestions.'
                return
            }
            $loaded = Get-Module -Name PSReadLine
            if ($loaded -and ($loaded.Version -ge [version]'2.2.0')) {
                'PSReadLine ' + $loaded.Version + ': suggestions from your history are on. F2 switches between the list and the inline text.'
                return
            }
            $now = 'not loaded'
            if ($loaded) { $now = [string]$loaded.Version }
            'PSReadLine here is ' + $now + '; suggestions need 2.2 or newer. Installing it for your user from the PowerShell Gallery...'
            try {
                Install-Module -Name PSReadLine -Scope CurrentUser -Force -SkipPublisherCheck -AllowClobber -ErrorAction Stop
                'Done. Open a new tab: what you type is completed from your history.'
            } catch {
                Write-Error ('rhistory: could not install PSReadLine: ' + $_.Exception.Message)
            }
        }
    }

    # ---- rconfig: the settings editor -----------------------------------------------------------

    if ($env:RUSTY_NO_CONFIG -ne '1') {
        function global:rconfig {
            Set-StrictMode -Version 2.0
            $tool = $null
            $found = Get-Command -Name 'rusty-config' -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($found) { $tool = $found.Source }
            if (-not $tool) {
                # Next to rterm.exe: one folder above the shell folder and above the bin folder of an install.
                $dirs = @()
                if ($global:__RustyState.ShellDir) { $dirs += (Split-Path -Parent $global:__RustyState.ShellDir) }
                if ([System.IO.Path]::IsPathRooted($global:RustyPromptExe)) {
                    $dirs += (Split-Path -Parent (Split-Path -Parent $global:RustyPromptExe))
                }
                foreach ($dir in $dirs) {
                    $candidate = Join-Path $dir 'rusty-config.exe'
                    if ($dir -and (Test-Path -LiteralPath $candidate)) { $tool = $candidate; break }
                }
            }
            if (-not $tool) {
                Write-Error 'rconfig: rusty-config.exe was not found'
                return
            }
            & $tool @args
        }
        # The literal name, for the shells that do resolve it.
        try { Set-Item -Path 'function:/config' -Value { rconfig @args } -ErrorAction Stop } catch { }
    }

    # ---- z: jump to a directory by fragment ---------------------------------------------------

    if ($env:RUSTY_NO_Z -ne '1') {
        function global:z {
            Set-StrictMode -Version 2.0
            $fragments = @($args | ForEach-Object { [string]$_ })
            if ($fragments.Count -eq 0) {
                & $global:RustyPromptExe z list
                return
            }
            if (($fragments.Count -eq 1) -and (Test-Path -LiteralPath $fragments[0] -PathType Container)) {
                Set-Location -LiteralPath $fragments[0]
                return
            }
            $target = & $global:RustyPromptExe z query @fragments
            if (($LASTEXITCODE -eq 0) -and $target) {
                Set-Location -LiteralPath ([string]$target)
            } else {
                Write-Error ('z: no directory matches ' + ($fragments -join ' '))
            }
        }
    }

    # ---- small conveniences -----------------------------------------------------------------

    if ($env:RUSTY_NO_ALIASES -ne '1') {
        # In-memory lookup (no PATH search): only aliases and functions count as taken.
        $kinds = [System.Management.Automation.CommandTypes]'Alias,Function'
        $free = { param($n) $null -eq $ExecutionContext.SessionState.InvokeCommand.GetCommand($n, $kinds) }
        if (& $free '..') { function global:.. { Set-Location .. } }
        if (& $free '...') { function global:... { Set-Location ..\.. } }
        if (& $free 'll') { function global:ll { Get-ChildItem @args } }
        if (& $free 'la') { function global:la { Get-ChildItem -Force @args } }
        if (& $free 'mkcd') {
            function global:mkcd {
                param([Parameter(Mandatory = $true, Position = 0)][string]$Path)
                New-Item -ItemType Directory -Force -Path $Path | Out-Null
                Set-Location -LiteralPath $Path
            }
        }
    }
}

# Optional Unix commands (the script is provided by the utils package; nothing happens if absent).
if ($env:RUSTY_UNIX -eq '1') {
    $__rustyUnix = $env:RUSTY_UNIX_SCRIPT
    if (-not $__rustyUnix) {
        $__rustyDir = $null
        if ([System.IO.Path]::IsPathRooted($global:RustyPromptExe)) { $__rustyDir = Split-Path -Parent $global:RustyPromptExe }
        if ($__rustyDir) {
            foreach ($__rustyCandidate in @(
                    (Join-Path $__rustyDir 'rusty-unix.ps1'),
                    (Join-Path $__rustyDir '..\shell\rusty-unix.ps1'),
                    (Join-Path $__rustyDir '..\utils\shell\rusty-unix.ps1'))) {
                if (Test-Path -LiteralPath $__rustyCandidate) { $__rustyUnix = $__rustyCandidate; break }
            }
        }
    }
    if ($__rustyUnix -and (Test-Path -LiteralPath $__rustyUnix)) { . $__rustyUnix }
    Remove-Variable -Name __rustyUnix, __rustyDir, __rustyCandidate -ErrorAction SilentlyContinue
}
