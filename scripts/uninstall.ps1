<#
.SYNOPSIS
  Removes everything scripts\install.ps1 created for the current user. No admin rights, no COM.

.DESCRIPTION
  Removes the Explorer context menu keys, the Start Menu and Desktop shortcuts, the install
  folder's PATH entry, and the files copied to the install folder (the folder itself only if it
  ends up empty). Safe to run when nothing is installed or when run twice.
  The user's configuration files are never touched.

.PARAMETER InstallDir
  Folder given to install.ps1. Default: %LOCALAPPDATA%\Programs\Rusty.
#>
[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\Rusty')
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Run from the installed copy (rterm.exe next to this script) without -InstallDir: clean that folder.
if (-not $PSBoundParameters.ContainsKey('InstallDir') -and (Test-Path -LiteralPath (Join-Path $PSScriptRoot 'rterm.exe') -PathType Leaf)) {
    $InstallDir = $PSScriptRoot
}

# Same values as install.ps1.
$MenuKeyName = 'Rusty'
$MenuSubKeys = @(
    'Software\Classes\Directory\shell',
    'Software\Classes\Directory\Background\shell',
    'Software\Classes\Drive\shell'
)

function Write-Step([string]$Text) {
    Write-Host "  $Text"
}

function Remove-ContextMenu {
    foreach ($parent in $MenuSubKeys) {
        $path = "$parent\$MenuKeyName"
        # throwOnMissingSubKey = $false: nothing to do when it is already gone.
        [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($path, $false)
    }
    Write-Step 'Context menu removed'
}

function Remove-Shortcut([string]$Path) {
    if (Test-Path -LiteralPath $Path -PathType Leaf) {
        Remove-Item -LiteralPath $Path -Force
        Write-Step "Removed: $Path"
    }
}

function Remove-FromUserPath([string]$Dir) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        $raw = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $entries = @($raw -split ';' | Where-Object { $_ -ne '' })
        $wanted = $Dir.TrimEnd('\')
        $kept = @($entries | Where-Object { $_.TrimEnd('\') -ine $wanted })
        if ($kept.Count -eq $entries.Count) { return }
        $key.SetValue('Path', ($kept -join ';'), [Microsoft.Win32.RegistryValueKind]::ExpandString)
    } finally {
        $key.Close()
    }
    Write-Step "PATH: removed $Dir"
    try {
        if (-not ('RustyInstall.Native' -as [type])) {
            Add-Type -Namespace RustyInstall -Name Native -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError = true, CharSet = System.Runtime.InteropServices.CharSet.Auto)]
public static extern System.IntPtr SendMessageTimeout(System.IntPtr hWnd, uint Msg, System.UIntPtr wParam, string lParam, uint flags, uint timeout, out System.UIntPtr result);
'@
        }
        $result = [UIntPtr]::Zero
        # HWND_BROADCAST, WM_SETTINGCHANGE, SMTO_ABORTIFHUNG
        [void][RustyInstall.Native]::SendMessageTimeout([IntPtr]0xFFFF, 0x1A, [UIntPtr]::Zero, 'Environment', 2, 5000, [ref]$result)
    } catch {
        Write-Warning 'Could not notify Explorer of the PATH change.'
    }
}

# Removes the Unix command links, rusty-utils.exe, the alias script and bin\ (if empty).
function Remove-Utils([string]$Dir) {
    $bin = Join-Path $Dir 'bin'
    if (Test-Path -LiteralPath $bin -PathType Container) {
        $exe = Join-Path $bin 'rusty-utils.exe'
        $names = @()
        if (Test-Path -LiteralPath $exe -PathType Leaf) {
            try { $names = @(& $exe --list) } catch { $names = @() }
        }
        foreach ($n in (@($names) + 'rusty-utils')) {
            $file = Join-Path $bin "$n.exe"
            if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { continue }
            try {
                Remove-Item -LiteralPath $file -Force
            } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
                Write-Warning "Cannot remove $file (in use?)"
            }
        }
        if (@(Get-ChildItem -LiteralPath $bin -Force).Count -eq 0) {
            Remove-Item -LiteralPath $bin -Force
        }
        Write-Step "Unix commands removed: $bin"
    }
    $alias = Join-Path $Dir 'rusty-unix.ps1'
    if (Test-Path -LiteralPath $alias -PathType Leaf) { Remove-Item -LiteralPath $alias -Force }
}

function Remove-InstallFiles([string]$Dir) {
    if (-not (Test-Path -LiteralPath $Dir -PathType Container)) { return }
    foreach ($name in @('rterm.exe', 'uninstall.ps1')) {
        $file = Join-Path $Dir $name
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { continue }
        try {
            Remove-Item -LiteralPath $file -Force
            Write-Step "Removido: $file"
        } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
            Write-Warning "Cannot remove $file (in use?)"
        }
    }
    if (@(Get-ChildItem -LiteralPath $Dir -Force).Count -eq 0) {
        Remove-Item -LiteralPath $Dir -Force
        Write-Step "Removed: $Dir"
    } else {
        Write-Step "Kept (not empty): $Dir"
    }
}

Write-Host 'Removing Rusty'
Remove-ContextMenu
Remove-Shortcut (Join-Path ([Environment]::GetFolderPath('Programs')) 'Rusty.lnk')
Remove-Shortcut (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Rusty.lnk')
Remove-FromUserPath (Join-Path $InstallDir 'bin')
Remove-FromUserPath $InstallDir
Remove-Utils $InstallDir
Remove-InstallFiles $InstallDir
Write-Host 'Done.'
