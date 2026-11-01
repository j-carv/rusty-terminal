<#
.SYNOPSIS
  Installs Rusty (rterm.exe) for the current user. No admin rights, no COM.

.DESCRIPTION
  Creates, all under the current user:
    - %LOCALAPPDATA%\Programs\Rusty\rterm.exe (and a copy of uninstall.ps1)
    - Explorer context menu "Abrir Rusty aqui" on folders, folder background and drives
      (HKCU\Software\Classes\{Directory,Directory\Background,Drive}\shell\Rusty)
    - Start Menu shortcut "Rusty.lnk" (and Desktop with -Desktop)
    - optionally the install folder in the user PATH (-AddToPath)
  Running it again is safe: every step overwrites what a previous run created.
  scripts\uninstall.ps1 removes everything this script creates.

  The .lnk files are written byte by byte (MS-SHLLINK), so WScript.Shell / IShellLink are
  never used. Their layout is checked on Linux by scripts\install-check.py.

.PARAMETER Source
  Path of rterm.exe to install. Default: rterm.exe next to this script, then the usual
  cargo output folders of this repository (release builds).

.PARAMETER InstallDir
  Destination folder. Default: %LOCALAPPDATA%\Programs\Rusty.

.PARAMETER Shell
  Shell opened by the context menu: auto (pwsh, then powershell, then cmd), pwsh, powershell or cmd.

.PARAMETER Desktop
  Also creates a Desktop shortcut.

.PARAMETER AddToPath
  Appends the install folder to the user PATH.

.PARAMETER NoContextMenu
  Skips the Explorer context menu.

.PARAMETER NoStartMenu
  Skips the Start Menu shortcut.
#>
[CmdletBinding()]
param(
    [string]$Source,
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\Rusty'),
    [ValidateSet('auto', 'pwsh', 'powershell', 'cmd')]
    [string]$Shell = 'auto',
    [switch]$Desktop,
    [switch]$AddToPath,
    [switch]$NoContextMenu,
    [switch]$NoStartMenu
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# ----------------------------------------------------------------------------------------------
# Constants. The values below are also read by scripts/install-check.py (keep the format).

$MenuText = 'Abrir Rusty aqui'
$MenuKeyName = 'Rusty'
$MenuSubKeys = @(
    'Software\Classes\Directory\shell',
    'Software\Classes\Directory\Background\shell',
    'Software\Classes\Drive\shell'
)
# rterm has no --cwd yet, so the directory travels inside --cmd. %V is the folder, expanded by
# Explorer. PowerShell reads it from a single-quoted string (no backslash-before-quote problem
# for drive roots such as C:\). cmd gets "%V." for the same reason ("C:\." is the same folder).
$PsArguments = "-NoLogo -NoExit -Command Set-Location -LiteralPath '%V'"
$CmdArguments = 'cmd.exe /k cd /d \"%V.\"'

# .lnk (MS-SHLLINK) fields. LinkFlags: HasLinkInfo | HasName | HasWorkingDir | HasIconLocation | IsUnicode
$LnkFlags = 0x000000D6
$LnkShowNormal = 1
$LnkDescription = 'Rusty terminal'

# ----------------------------------------------------------------------------------------------
# Helpers

function Write-Step([string]$Text) {
    Write-Host "  $Text"
}

function Find-Source {
    if ($Source) {
        if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) {
            throw "Arquivo nao encontrado: $Source"
        }
        return (Resolve-Path -LiteralPath $Source).ProviderPath
    }
    $root = Split-Path -Parent $PSScriptRoot
    $candidates = @(
        (Join-Path $PSScriptRoot 'rterm.exe'),
        (Join-Path $root 'rterm.exe'),
        (Join-Path $root 'target\release\rterm.exe'),
        (Join-Path $root 'target\x86_64-pc-windows-msvc\release\rterm.exe'),
        (Join-Path $root 'target\x86_64-pc-windows-gnu\release\rterm.exe')
    )
    foreach ($c in $candidates) {
        if (Test-Path -LiteralPath $c -PathType Leaf) { return $c }
    }
    throw 'rterm.exe nao encontrado. Rode "cargo build --release" ou passe -Source <caminho>.'
}

# Name of the shell program the context menu starts.
function Resolve-ShellName {
    if ($Shell -ne 'auto') { return "$Shell.exe" }
    foreach ($name in @('pwsh', 'powershell')) {
        if (Get-Command -Name "$name.exe" -CommandType Application -ErrorAction SilentlyContinue) {
            return "$name.exe"
        }
    }
    return 'cmd.exe'
}

# Full command line of the context-menu verb.
function New-VerbCommand([string]$Exe, [string]$ShellName) {
    if ($ShellName -eq 'cmd.exe') {
        $inner = $CmdArguments
    } else {
        $inner = "$ShellName $PsArguments"
    }
    return ('"{0}" --cmd "{1}"' -f $Exe, $inner)
}

function Install-ContextMenu([string]$Exe, [string]$ShellName) {
    $command = New-VerbCommand $Exe $ShellName
    foreach ($parent in $MenuSubKeys) {
        $path = "$parent\$MenuKeyName"
        $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($path)
        try {
            $key.SetValue('', $MenuText)
            $key.SetValue('Icon', ('"{0}",0' -f $Exe))
        } finally {
            $key.Close()
        }
        $cmdKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey("$path\command")
        try {
            $cmdKey.SetValue('', $command)
        } finally {
            $cmdKey.Close()
        }
    }
    Write-Step "Menu de contexto: '$MenuText' ($ShellName)"
}

# ---- .lnk writer (MS-SHLLINK, no COM) --------------------------------------------------------
#
# Layout, in file order:
#   ShellLinkHeader     76 bytes: size 0x4C, LinkCLSID, LinkFlags, attributes, 3 FILETIMEs,
#                       file size, icon index, show command, hot key, 10 reserved bytes
#   (LinkTargetIDList   omitted: it is optional; the shell rebuilds it from LinkInfo)
#   LinkInfo            VolumeID (fixed drive, no label) + LocalBasePath (ANSI and Unicode)
#   StringData          NAME, WORKING_DIR, ICON_LOCATION as UTF-16 with a 16-bit length
#   ExtraData           a 4-byte TerminalBlock (zero)
function New-LnkBytes([string]$Target, [string]$WorkDir, [string]$IconPath, [int]$IconIndex) {
    $ms = New-Object System.IO.MemoryStream
    $w = New-Object System.IO.BinaryWriter($ms)
    $ansi = [System.Text.Encoding]::ASCII      # non-ASCII becomes '?'; the Unicode copy is exact
    $uni = [System.Text.Encoding]::Unicode     # UTF-16LE

    # ShellLinkHeader
    $w.Write([uint32]0x4C)
    $w.Write([byte[]](0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00,
                      0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46))   # 00021401-0000-0000-C000-000000000046
    $w.Write([uint32]$LnkFlags)
    $w.Write([uint32]0x20)                    # FILE_ATTRIBUTE_ARCHIVE
    $w.Write([uint64]0)                       # CreationTime
    $w.Write([uint64]0)                       # AccessTime
    $w.Write([uint64]0)                       # WriteTime
    $w.Write([uint32]0)                       # FileSize
    $w.Write([int32]$IconIndex)
    $w.Write([uint32]$LnkShowNormal)
    $w.Write([uint16]0)                       # HotKey
    $w.Write([uint16]0)                       # Reserved1
    $w.Write([uint32]0)                       # Reserved2
    $w.Write([uint32]0)                       # Reserved3

    # LinkInfo, header size 0x24 (with the optional Unicode offsets)
    $baseAnsi = $ansi.GetBytes($Target)
    $baseUni = $uni.GetBytes($Target)
    $headerSize = 0x24
    $volumeSize = 0x11                        # 16 fixed bytes + empty NUL-terminated label
    $volumeOffset = $headerSize
    $baseOffset = $volumeOffset + $volumeSize
    $suffixOffset = $baseOffset + $baseAnsi.Length + 1
    $baseUniOffset = $suffixOffset + 1
    $suffixUniOffset = $baseUniOffset + $baseUni.Length + 2
    $linkInfoSize = $suffixUniOffset + 2
    $w.Write([uint32]$linkInfoSize)
    $w.Write([uint32]$headerSize)
    $w.Write([uint32]1)                       # VolumeIDAndLocalBasePath
    $w.Write([uint32]$volumeOffset)
    $w.Write([uint32]$baseOffset)
    $w.Write([uint32]0)                       # CommonNetworkRelativeLinkOffset
    $w.Write([uint32]$suffixOffset)
    $w.Write([uint32]$baseUniOffset)
    $w.Write([uint32]$suffixUniOffset)
    $w.Write([uint32]$volumeSize)             # VolumeID
    $w.Write([uint32]3)                       # DRIVE_FIXED
    $w.Write([uint32]0)                       # DriveSerialNumber
    $w.Write([uint32]0x10)                    # VolumeLabelOffset
    $w.Write([byte]0)                         # empty label
    $w.Write([byte[]]$baseAnsi)
    $w.Write([byte]0)
    $w.Write([byte]0)                         # CommonPathSuffix (empty)
    $w.Write([byte[]]$baseUni)
    $w.Write([uint16]0)
    $w.Write([uint16]0)                       # CommonPathSuffixUnicode (empty)

    # StringData (IsUnicode): NAME, WORKING_DIR, ICON_LOCATION
    foreach ($s in @($LnkDescription, $WorkDir, $IconPath)) {
        $w.Write([uint16]$s.Length)
        $w.Write([byte[]]$uni.GetBytes($s))
    }

    # ExtraData: TerminalBlock
    $w.Write([uint32]0)

    $w.Flush()
    $bytes = $ms.ToArray()
    $w.Close()
    return , $bytes
}

function Install-Shortcut([string]$Path, [string]$Exe) {
    $bytes = New-LnkBytes $Exe (Split-Path -Parent $Exe) $Exe 0
    [System.IO.File]::WriteAllBytes($Path, $bytes)
    Write-Step "Atalho: $Path"
}

# ---- user PATH -------------------------------------------------------------------------------

function Get-UserPathRaw {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        # Keep %VARS% unexpanded so rewriting the value does not flatten other entries.
        return [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    } finally {
        $key.Close()
    }
}

function Set-UserPathRaw([string]$Value) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        $key.SetValue('Path', $Value, [Microsoft.Win32.RegistryValueKind]::ExpandString)
    } finally {
        $key.Close()
    }
}

# Tells running programs (Explorer) that the environment changed. Failure is not fatal.
function Send-EnvironmentChange {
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
        Write-Warning 'Nao foi possivel avisar o Explorer da mudanca no PATH; abra uma nova sessao para enxerga-la.'
    }
}

function Add-ToUserPath([string]$Dir) {
    $entries = @((Get-UserPathRaw) -split ';' | Where-Object { $_ -ne '' })
    $wanted = $Dir.TrimEnd('\')
    foreach ($e in $entries) {
        if ($e.TrimEnd('\') -ieq $wanted) {
            Write-Step 'PATH: ja contem a pasta do Rusty'
            return
        }
    }
    Set-UserPathRaw ((@($entries) + $Dir) -join ';')
    Send-EnvironmentChange
    Write-Step "PATH do usuario: adicionado $Dir"
}

# ----------------------------------------------------------------------------------------------
# Main

$src = Find-Source
$dest = Join-Path $InstallDir 'rterm.exe'
Write-Host "Instalando Rusty em $InstallDir"

New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
$sameFile = (Test-Path -LiteralPath $dest) -and ((Resolve-Path -LiteralPath $dest).ProviderPath -ieq $src)
if (-not $sameFile) {
    try {
        Copy-Item -LiteralPath $src -Destination $dest -Force
    } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
        throw "Nao foi possivel sobrescrever $dest. Feche o Rusty e rode de novo. ($($_.Exception.Message))"
    }
}
Write-Step "Copiado: $dest"

$uninstallSrc = Join-Path $PSScriptRoot 'uninstall.ps1'
if (Test-Path -LiteralPath $uninstallSrc -PathType Leaf) {
    Copy-Item -LiteralPath $uninstallSrc -Destination (Join-Path $InstallDir 'uninstall.ps1') -Force
}

if (-not $NoContextMenu) {
    Install-ContextMenu $dest (Resolve-ShellName)
}
if (-not $NoStartMenu) {
    Install-Shortcut (Join-Path ([Environment]::GetFolderPath('Programs')) 'Rusty.lnk') $dest
}
if ($Desktop) {
    Install-Shortcut (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Rusty.lnk') $dest
}
if ($AddToPath) {
    Add-ToUserPath $InstallDir
}

Write-Host 'Pronto. Para remover: scripts\uninstall.ps1 (ou uninstall.ps1 na pasta de instalacao).'
