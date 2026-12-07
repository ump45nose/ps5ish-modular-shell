param(
    [string]$OutputRoot = (Join-Path (Split-Path $PSScriptRoot -Parent) 'artifacts\console')
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$console = Join-Path $root 'console'
$ui = Join-Path $console 'ui'
$target = 'x86_64-pc-windows-msvc'
$rustBin = Join-Path $env:USERPROFILE '.cargo\bin'
$rustup = Join-Path $rustBin 'rustup.exe'
$cargo = Join-Path $rustBin 'cargo.exe'

function Invoke-Checked {
    param([string]$Step, [string]$Executable, [string[]]$Arguments)
    Write-Host "== $Step =="
    & $Executable @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Step failed (exit code $LASTEXITCODE): $Executable"
    }
}

function Assert-Amd64 {
    param([string]$Path)
    $stream = [IO.File]::OpenRead($Path)
    $reader = New-Object IO.BinaryReader($stream)
    try {
        if ($reader.ReadUInt16() -ne 0x5A4D) { throw "Invalid DOS header: $Path" }
        $stream.Position = 0x3c
        $offset = $reader.ReadInt32()
        if ($offset -lt 0 -or $offset + 6 -gt $stream.Length) { throw "Invalid PE offset: $Path" }
        $stream.Position = $offset
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) { throw "Expected AMD64 PE: $Path" }
    } finally { $reader.Dispose(); $stream.Dispose() }
}

function Assert-SdlExports {
    param([string]$Path)
    if (-not ('ConsoleSdlNative' -as [type])) {
        Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class ConsoleSdlNative {
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] public static extern IntPtr LoadLibraryEx(string name, IntPtr file, uint flags);
    [DllImport("kernel32", CharSet = CharSet.Ansi, ExactSpelling = true)] public static extern IntPtr GetProcAddress(IntPtr module, string name);
    [DllImport("kernel32")] public static extern bool FreeLibrary(IntPtr module);
}
"@
    }
    $module = [ConsoleSdlNative]::LoadLibraryEx($Path, [IntPtr]::Zero, 0x1100)
    if ($module -eq [IntPtr]::Zero) { throw "Cannot load SDL2: $Path (Windows error $([Runtime.InteropServices.Marshal]::GetLastWin32Error()))" }
    try {
        foreach ($name in @('SDL_GetVersion', 'SDL_SetHint', 'SDL_Init', 'SDL_Quit', 'SDL_WaitEventTimeout',
            'SDL_PumpEvents', 'SDL_FlushEvents', 'SDL_NumJoysticks', 'SDL_IsGameController',
            'SDL_GameControllerOpen', 'SDL_GameControllerClose', 'SDL_GameControllerGetJoystick',
            'SDL_JoystickInstanceID', 'SDL_GameControllerGetButton', 'SDL_GameControllerGetAxis', 'SDL_GameControllerName')) {
            if ([ConsoleSdlNative]::GetProcAddress($module, $name) -eq [IntPtr]::Zero) { throw "Missing $name in $Path" }
        }
    } finally { [void][ConsoleSdlNative]::FreeLibrary($module) }
}

function Assert-ConsoleManifest {
    param([string]$Directory, [string[]]$ExpectedPaths)
    $manifestPath = Join-Path $Directory 'console-manifest.json'
    $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
    if ($manifest.schema -ne 1 -or $manifest.target -ne $target -or -not $manifest.version -or -not $manifest.builtAtUtc) { throw "Invalid manifest: $manifestPath" }
    $expected = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
    foreach ($path in $ExpectedPaths) { if (-not $expected.Add($path)) { throw "Duplicate expected path: $path" } }
    $seen = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
    $previous = $null
    foreach ($entry in $manifest.files) {
        $path = [string]$entry.path
        if ($path -notmatch '^[^\\:]+(?:/[^\\:]+)*$' -or $path -match '(^|/)\.\.?(/|$)' -or
            -not $expected.Contains($path) -or -not $seen.Add($path) -or
            ($null -ne $previous -and [StringComparer]::Ordinal.Compare($previous, $path) -ge 0)) { throw "Invalid manifest path: $path" }
        $previous = $path
        $file = Join-Path $Directory ($path.Replace('/', [IO.Path]::DirectorySeparatorChar))
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing manifest file: $file" }
        if ((Get-Item -LiteralPath $file).Length -ne $entry.size -or (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $entry.sha256) { throw "Manifest size or SHA-256 mismatch: $file" }
    }
    if ($seen.Count -ne $expected.Count) { throw "Manifest is missing expected files: $manifestPath" }
    $base = [IO.Path]::GetFullPath($Directory).TrimEnd('\') + '\'
    $directories = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
    foreach ($path in $ExpectedPaths) {
        $parts = $path.Split('/')
        for ($i = 1; $i -lt $parts.Count; $i++) { [void]$directories.Add(($parts[0..($i - 1)] -join '/')) }
    }
    foreach ($item in Get-ChildItem -LiteralPath $Directory -Recurse -Force) {
        if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw "Reparse point in staging: $($item.FullName)" }
        $relative = $item.FullName.Substring($base.Length).Replace('\', '/')
        if ($item.PSIsContainer) {
            if (-not $directories.Contains($relative)) { throw "Unexpected directory: $($item.FullName)" }
            continue
        }
        if ($relative -ne 'console-manifest.json' -and -not $seen.Contains($relative)) { throw "Unexpected staged file: $($item.FullName)" }
    }
}

function Test-WithinPath {
    param([string]$Path, [string]$Parent)
    $parentPath = [IO.Path]::GetFullPath($Parent).TrimEnd('\')
    return $Path.Equals($parentPath, [StringComparison]::OrdinalIgnoreCase) -or
        $Path.StartsWith($parentPath + '\', [StringComparison]::OrdinalIgnoreCase)
}

function Assert-OutputRoot {
    param([string]$Path)
    $volume = [IO.Path]::GetPathRoot($Path)
    if ($Path.Equals($volume, [StringComparison]::OrdinalIgnoreCase)) { throw "OutputRoot cannot be a volume root: $Path" }
    foreach ($component in $Path.Substring($volume.Length).Split('\')) {
        if (-not $component -or $component -match '[ .]$|:|^(?i:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(?:\.|$)') { throw "Unsafe OutputRoot path component: $Path" }
    }
    $commonGit = @(& git -C $root rev-parse --git-common-dir 2>&1)
    if ($LASTEXITCODE -ne 0 -or $commonGit.Count -ne 1) { throw "Cannot identify repository root: $commonGit" }
    $gitPath = [string]$commonGit[0]
    if (-not [IO.Path]::IsPathRooted($gitPath)) { $gitPath = Join-Path $root $gitPath }
    $mainRoot = Split-Path ([IO.Path]::GetFullPath($gitPath)) -Parent
    foreach ($repo in @($root, $mainRoot)) {
        $repo = [IO.Path]::GetFullPath($repo).TrimEnd('\')
        if ((Test-WithinPath $repo $Path) -or ((Test-WithinPath $Path $repo) -and -not (Test-WithinPath $Path (Join-Path $repo 'artifacts')))) {
            throw "OutputRoot overlaps repository source: $Path"
        }
        $legacy = Join-Path $repo 'artifacts\standalone'
        if ((Test-WithinPath $Path $legacy) -or (Test-WithinPath $legacy $Path)) { throw "OutputRoot overlaps standalone: $Path" }
    }
    $data = Join-Path $env:LOCALAPPDATA 'ModularShell'
    if ((Test-WithinPath $Path $data) -or (Test-WithinPath $data $Path)) { throw "OutputRoot overlaps user data: $Path" }
    $current = $Path
    while ($current) {
        if (Test-Path -LiteralPath $current) {
            $item = Get-Item -LiteralPath $current -Force
            if (($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw "Reparse point in OutputRoot path: $current" }
            if (-not $item.PSIsContainer) { throw "OutputRoot path is not a directory: $current" }
        }
        $parent = Split-Path $current -Parent
        if (-not $parent -or $parent -eq $current) { break }
        $current = $parent
    }
}

function Assert-ExistingConsole {
    param([string]$Directory)
    $manifestPath = Join-Path $Directory 'console-manifest.json'
    if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) { throw "Existing installation has no manifest: $Directory" }
    $old = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
    $oldPaths = [string[]]@($old.files | ForEach-Object { [string]$_.path })
    $fixed = @('ModularShell.Console.exe', 'runtimes/win-x64/native/SDL2.dll', 'runtimes/win-x64/native/LICENSE.txt')
    $installers = @($oldPaths | Where-Object { $_ -match '^installer/(?:SOFALUD|Modular Shell Console)_[^/\\:]+_x64-setup\.exe$' })
    $pluginPaths = @($oldPaths | Where-Object { $_ -match '^plugins/[A-Za-z0-9_-]+/plugin\.json$' })
    $hasYtdlp = $oldPaths -ccontains 'tools/yt-dlp.exe'
    if ($oldPaths.Count -ne (4 + $pluginPaths.Count + [int]$hasYtdlp) -or $installers.Count -ne 1 -or @($fixed | Where-Object { $oldPaths -cnotcontains $_ }).Count -ne 0) {
        throw "Existing installation manifest is not a recognized console package: $manifestPath"
    }
    Assert-ConsoleManifest $Directory $oldPaths
    $allowedDirs = @('runtimes', 'runtimes\win-x64', 'runtimes\win-x64\native', 'installer')
    if ($hasYtdlp) { $allowedDirs += 'tools' }
    if ($pluginPaths.Count -gt 0) { $allowedDirs += 'plugins'; $allowedDirs += @($pluginPaths | ForEach-Object { 'plugins\' + $_.Split('/')[1] }) }
    $base = $Directory.TrimEnd('\') + '\'
    foreach ($item in Get-ChildItem -LiteralPath $Directory -Recurse -Force) {
        if ($item.PSIsContainer -and $allowedDirs -cnotcontains $item.FullName.Substring($base.Length)) { throw "Unexpected installation directory: $($item.FullName)" }
        if (-not $item.PSIsContainer) {
            try { $handle = [IO.File]::Open($item.FullName, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None); $handle.Dispose() }
            catch { throw "Installation file is in use or inaccessible: $($item.FullName): $_" }
        }
    }
}

function Publish-Console {
    param([string]$Staging, [string]$Destination, [string[]]$ExpectedPaths)
    Assert-OutputRoot $Destination
    Assert-ConsoleManifest $Staging $ExpectedPaths
    $backup = Join-Path (Split-Path $Destination -Parent) ('.' + (Split-Path $Destination -Leaf) + '-backup-' + [guid]::NewGuid().ToString('N'))
    $hadPrevious = Test-Path -LiteralPath $Destination
    if ($hadPrevious) { Assert-ExistingConsole $Destination }
    $movedPrevious = $false
    $published = $false
    try {
        if ($hadPrevious) { Move-Item -LiteralPath $Destination -Destination $backup; $movedPrevious = $true }
        Move-Item -LiteralPath $Staging -Destination $Destination
        $published = $true
        Assert-ConsoleManifest $Destination $ExpectedPaths
        $installedManifestHash = (Get-FileHash -LiteralPath (Join-Path $Destination 'console-manifest.json') -Algorithm SHA256).Hash
    } catch {
        $failure = $_
        try {
            if ($published) { Move-Item -LiteralPath $Destination -Destination $Staging }
            if ($movedPrevious) { Move-Item -LiteralPath $backup -Destination $Destination }
        } catch { throw "Publication failed: $failure. Recovery failed: $_. Previous installation remains at $backup" }
        throw "Publication failed and previous installation restored when present: $failure"
    }
    if ($movedPrevious) {
        # The new installation is committed. Recursive deletion can fail partway, so
        # an incomplete backup must never be promoted back over the verified one.
        try { Remove-Item -LiteralPath $backup -Recurse -Force }
        catch { Write-Warning "Installed successfully, but backup cleanup failed at ${backup}: $_" }
    }
    Write-Host "Installed and verified: $Destination"
    Write-Host "Installed manifest SHA-256: $installedManifestHash"
}

try {
    if (-not [Environment]::Is64BitOperatingSystem -or
        -not [Environment]::Is64BitProcess -or
        [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne [System.Runtime.InteropServices.Architecture]::X64 -or
        $env:OS -ne 'Windows_NT') {
        throw 'A native Windows x64 host and x64 PowerShell are required.'
    }
    # This command runs native integration tests before publishing. Check their
    # prerequisites before installing dependencies or spending time compiling.
    if ([Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0 -or -not [Environment]::UserInteractive) {
        throw 'Console validation requires a signed-in Windows desktop. Run this script from that user desktop terminal, not Session 0 or a service. Native window/DWM tests cannot run in this session.'
    }
    try {
        Add-Type -AssemblyName System.Security
        $probe = [byte[]](1, 2, 3, 4)
        $encryptedProbe = [Security.Cryptography.ProtectedData]::Protect($probe, $null, [Security.Cryptography.DataProtectionScope]::CurrentUser)
        $decryptedProbe = [Security.Cryptography.ProtectedData]::Unprotect($encryptedProbe, $null, [Security.Cryptography.DataProtectionScope]::CurrentUser)
        if ([Convert]::ToBase64String($probe) -ne [Convert]::ToBase64String($decryptedProbe)) {
            throw 'DPAPI round-trip mismatch'
        }
    } catch {
        throw 'Current-user Windows credential encryption (DPAPI) is unavailable. Verify the signed-in user profile and its encryption permissions before running the build. This also affects account and plugin credential tests; no credentials were read or written by this check.'
    }
    if ([string]::IsNullOrWhiteSpace($OutputRoot)) { throw 'OutputRoot must be a nonempty path.' }
    $OutputRoot = [IO.Path]::GetFullPath($OutputRoot)
    Assert-OutputRoot $OutputRoot
    foreach ($file in @($rustup, $cargo)) {
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) {
            throw "Official user-level Rustup is required; missing $file"
        }
    }
    $env:PATH = "$rustBin;$env:PATH"
    $toolchain = @(& $rustup show active-toolchain 2>&1)
    if ($LASTEXITCODE -ne 0 -or "$toolchain" -notmatch '^\S+-x86_64-pc-windows-msvc(?:\s|$)') {
        throw "An active Rustup MSVC x64 toolchain is required: $toolchain"
    }
    $targets = @(& $rustup target list --installed 2>&1)
    if ($LASTEXITCODE -ne 0 -or $targets -notcontains $target) {
        throw "Rustup target $target is required: $targets"
    }
    $components = @(& $rustup component list --installed 2>&1)
    if ($LASTEXITCODE -ne 0 -or -not ($components -match '^rustfmt-') -or -not ($components -match '^clippy-')) {
        throw "Rustup rustfmt and clippy components are required: $components"
    }
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path -LiteralPath $vswhere -PathType Leaf)) { throw "Visual Studio Installer not found: $vswhere" }
    $vs = @(& $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>&1)
    if ($LASTEXITCODE -ne 0 -or $vs.Count -ne 1 -or -not (Test-Path -LiteralPath $vs[0] -PathType Container)) {
        throw "MSVC x64 build tools are required: $vs"
    }
    $kitsRoot = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' -ErrorAction SilentlyContinue).KitsRoot10
    $sdkLib = if ($kitsRoot) { Join-Path $kitsRoot 'Lib' } else { '' }
    $sdk = if ($sdkLib -and (Test-Path -LiteralPath $sdkLib)) {
        @(Get-ChildItem -LiteralPath $sdkLib -Directory | Where-Object {
            (Test-Path -LiteralPath (Join-Path $_.FullName 'um\x64\kernel32.lib')) -and
            (Test-Path -LiteralPath (Join-Path $_.FullName 'ucrt\x64\ucrt.lib'))
        })
    } else { @() }
    if ($sdk.Count -eq 0) { throw "Windows SDK x64 libraries are required: $sdkLib" }
    $node = Get-Command node.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    $corepack = Get-Command corepack.cmd -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $node -or -not $corepack) { throw 'Node 24 and Corepack are required on PATH.' }
    $nodeVersion = @(& $node.Source --version 2>&1)
    if ($LASTEXITCODE -ne 0 -or "$nodeVersion" -notmatch '^v24\.') { throw "Node 24 is required; found: $nodeVersion" }
    Invoke-Checked 'Corepack version' $corepack.Source @('--version')

    Push-Location $ui
    try {
        Invoke-Checked 'Install frozen UI dependencies' $corepack.Source @('pnpm', 'install', '--frozen-lockfile')
        $pnpmVersion = @(& $corepack.Source pnpm --version 2>&1)
        if ($LASTEXITCODE -ne 0 -or "$pnpmVersion" -ne '10.34.9') { throw "pnpm 10.34.9 is required; found: $pnpmVersion" }
    } finally { Pop-Location }

    # Tauri's build script checks bundle resources during clippy and tests too.
    $sourceResources = Join-Path $console 'target\bundle-resources'
    Invoke-Checked 'Restore official SDL2 2.32.4' 'powershell.exe' @('-NoProfile', '-File', (Join-Path $root 'scripts\restore-sdl2.ps1'), '-OutputRoot', $sourceResources)
    $sourceSdl = Join-Path $sourceResources 'runtimes\win-x64\native\SDL2.dll'
    Assert-Amd64 $sourceSdl
    Assert-SdlExports $sourceSdl
    Invoke-Checked 'Restore yt-dlp' 'powershell.exe' @('-NoProfile', '-File', (Join-Path $root 'scripts\restore-ytdlp.ps1'), '-OutputRoot', $sourceResources)
    Assert-Amd64 (Join-Path $sourceResources 'tools\yt-dlp.exe')

    Push-Location $console
    try {
        $tauriRoot = Join-Path $console 'target\tauri-cli-2.12.6'
        $tauriBin = Join-Path $tauriRoot 'bin'
        $tauri = Join-Path $tauriBin 'cargo-tauri.exe'
        $tauriVersion = if (Test-Path -LiteralPath $tauri -PathType Leaf) { @(& $tauri --version 2>&1) } else { @() }
        if ($tauriVersion.Count -ne 1 -or "$tauriVersion" -ne 'tauri-cli 2.12.6' -or $LASTEXITCODE -ne 0) {
            Invoke-Checked 'Install Tauri CLI 2.12.6' $cargo @('install', 'tauri-cli', '--version', '=2.12.6', '--locked', '--root', $tauriRoot, '--force')
        }
        $env:PATH = "$tauriBin;$env:PATH"
        $metadataText = @(& $cargo metadata --locked --no-deps --format-version 1 2>&1)
        if ($LASTEXITCODE -ne 0) { throw "Cargo metadata failed: $metadataText" }
        $metadata = ($metadataText -join "`n") | ConvertFrom-Json
        $package = @($metadata.packages | Where-Object { $_.name -eq 'modular-shell-console' })
        if ($package.Count -ne 1 -or -not $package[0].version) { throw 'Cannot determine console workspace version.' }
        $version = [string]$package[0].version

        # Tauri CLI rewrites Cargo.toml; build a disposable source copy.
        $buildCopy = Join-Path $console ("target\console-build-" + [guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $buildCopy | Out-Null
        $previousTargetDir = $env:CARGO_TARGET_DIR
        try {
            Copy-Item -LiteralPath (Join-Path $console 'Cargo.toml'), (Join-Path $console 'Cargo.lock') -Destination $buildCopy
            Copy-Item -LiteralPath (Join-Path $console 'crates'), (Join-Path $console 'src-tauri') -Destination $buildCopy -Recurse
            $copyUi = Join-Path $buildCopy 'ui'
            # The isolated Tauri source copy shares the real UI and frozen dependencies.
            New-Item -ItemType Junction -Path $copyUi -Target $ui | Out-Null
            $resources = Join-Path $buildCopy 'target\bundle-resources'
            New-Item -ItemType Directory -Path (Split-Path $resources -Parent) -Force | Out-Null
            Copy-Item -LiteralPath $sourceResources -Destination $resources -Recurse
            $sdl = Join-Path $resources 'runtimes\win-x64\native\SDL2.dll'
            $env:CARGO_TARGET_DIR = if ([string]::IsNullOrWhiteSpace($previousTargetDir)) { Join-Path $console 'target' } else { $previousTargetDir }
            $bundleConfig = Join-Path $buildCopy 'bundle-tools.json'
            [IO.File]::WriteAllText($bundleConfig, '{"bundle":{"resources":{"../target/bundle-resources/tools/yt-dlp.exe":"tools/yt-dlp.exe"}}}', (New-Object Text.UTF8Encoding($false)))
            Push-Location $buildCopy
            try { Invoke-Checked 'Tauri Release build' $cargo @('tauri', 'build', '--config', $bundleConfig, '--target', $target, '--', '--locked') }
            finally { Pop-Location }

            Invoke-Checked 'Rust formatting' $cargo @('fmt', '--all', '--', '--check')
            Invoke-Checked 'Rust clippy' $cargo @('clippy', '--locked', '--workspace', '--all-targets', '--target', $target)
            Invoke-Checked 'Rust workspace tests' $cargo @('test', '--locked', '--workspace', '--target', $target)

            $release = Join-Path $env:CARGO_TARGET_DIR "$target\release"
            $exe = Join-Path $release 'ModularShell.Console.exe'
            Assert-Amd64 $exe
            $installer = Join-Path $release ('bundle\nsis\SOFALUD_' + $version + '_x64-setup.exe')
            if (-not (Test-Path -LiteralPath $installer -PathType Leaf)) { throw "NSIS installer not found: $installer" }
            $destinationParent = Split-Path $OutputRoot -Parent
            New-Item -ItemType Directory -Path $destinationParent -Force | Out-Null
            Assert-OutputRoot $OutputRoot
            $staging = Join-Path $destinationParent ('.' + (Split-Path $OutputRoot -Leaf) + '-staging-' + [guid]::NewGuid().ToString('N'))
            $native = Join-Path $staging 'runtimes\win-x64\native'
            $installerDir = Join-Path $staging 'installer'
            New-Item -ItemType Directory -Path $native, $installerDir -Force | Out-Null
            Copy-Item -LiteralPath $exe -Destination (Join-Path $staging 'ModularShell.Console.exe')
            Copy-Item -LiteralPath $sdl, (Join-Path $resources 'runtimes\win-x64\native\LICENSE.txt') -Destination $native
            Copy-Item -LiteralPath $installer -Destination $installerDir
            $toolsDir = Join-Path $staging 'tools'
            New-Item -ItemType Directory -Path $toolsDir -Force | Out-Null
            Copy-Item -LiteralPath (Join-Path $resources 'tools\yt-dlp.exe') -Destination $toolsDir
            $paths = [string[]]@('ModularShell.Console.exe', 'runtimes/win-x64/native/SDL2.dll',
                'runtimes/win-x64/native/LICENSE.txt', 'tools/yt-dlp.exe', ('installer/' + [IO.Path]::GetFileName($installer)))
            $pluginRoot = Join-Path $console 'plugins'
            foreach ($plugin in Get-ChildItem -LiteralPath $pluginRoot -Directory) {
                if ($plugin.Name -notmatch '^[A-Za-z0-9_-]+$' -or ($plugin.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Invalid plugin directory: $($plugin.FullName)" }
                $source = Join-Path $plugin.FullName 'plugin.json'
                if (-not (Test-Path -LiteralPath $source -PathType Leaf)) { continue }
                if (((Get-Item -LiteralPath $source -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw "Invalid plugin manifest: $source" }
                $pluginDestination = Join-Path $staging ('plugins\' + $plugin.Name)
                New-Item -ItemType Directory -Path $pluginDestination -Force | Out-Null
                Copy-Item -LiteralPath $source -Destination (Join-Path $pluginDestination 'plugin.json')
                $paths += 'plugins/' + $plugin.Name + '/plugin.json'
            }
            [Array]::Sort($paths, [StringComparer]::Ordinal)
            $files = @($paths | ForEach-Object {
                $file = Join-Path $staging ($_.Replace('/', [IO.Path]::DirectorySeparatorChar))
                [ordered]@{ path = $_; size = (Get-Item -LiteralPath $file).Length; sha256 = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant() }
            })
            $manifest = [ordered]@{ schema = 1; version = $version; target = $target; builtAtUtc = [DateTime]::UtcNow.ToString('o'); files = $files }
            $manifestPath = Join-Path $staging 'console-manifest.json'
            $manifest | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $manifestPath -Encoding UTF8
            Assert-ConsoleManifest $staging $paths
            Write-Host "Staging verified: $staging"
            Write-Host "Manifest SHA-256: $((Get-FileHash -LiteralPath $manifestPath -Algorithm SHA256).Hash)"
        } finally {
            $env:CARGO_TARGET_DIR = $previousTargetDir
            if ($copyUi -and (Test-Path -LiteralPath $copyUi)) { [IO.Directory]::Delete($copyUi) }
            if (Test-Path -LiteralPath $buildCopy) { Remove-Item -LiteralPath $buildCopy -Recurse -Force }
        }
    } finally { Pop-Location }

    try { Publish-Console $staging $OutputRoot $paths }
    finally { if ($staging -and (Test-Path -LiteralPath $staging)) { Remove-Item -LiteralPath $staging -Recurse -Force } }
} catch {
    if ($staging -and (Test-Path -LiteralPath $staging)) { Remove-Item -LiteralPath $staging -Recurse -Force }
    Write-Error $_
    exit 1
}
