param(
    [ValidateSet('Debug', 'Release')]
    [string]$Configuration = 'Release',
    [switch]$SkipTests,
    [switch]$SkipRuntimeRestore,
    [string]$OutputRoot = ''
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$solution = Join-Path $root 'ModularShell.Standalone.sln'
$isWindowsHost = ($PSVersionTable.PSEdition -eq 'Desktop') -or [System.Runtime.InteropServices.RuntimeInformation]::IsOSPlatform([System.Runtime.InteropServices.OSPlatform]::Windows)

# 版本号统一从 src/Playnite/extension.yaml 读取；Windows 复用 scripts/version.ps1，跨平台保持同等校验规则。
if ($isWindowsHost) {
    . (Join-Path $PSScriptRoot 'version.ps1')
} else {
    $manifestPath = [IO.Path]::Combine($root, 'src', 'Playnite', 'extension.yaml')
    $versionLine = @(Get-Content -LiteralPath $manifestPath | Where-Object { $_ -match '^Version:' })
    if ($versionLine.Count -ne 1) { throw '扩展版本字段无效。' }
    $shellVersion = ($versionLine[0] -replace '^Version:\s*', '').Trim()
    if ($shellVersion -notmatch '^\d+\.\d+\.\d+$') { throw '扩展版本格式无效。' }
}

$targetOutput = if ([string]::IsNullOrWhiteSpace($OutputRoot)) {
    [IO.Path]::Combine($root, 'artifacts', 'standalone')
} else {
    $OutputRoot
}
$resolvedOut = [IO.Path]::GetFullPath($targetOutput)
$resolvedRoot = [IO.Path]::GetFullPath($root)
$fsRoot = [IO.Path]::GetPathRoot($resolvedOut)

if ([string]::Equals($resolvedOut.TrimEnd('\', '/'), $fsRoot.TrimEnd('\', '/'), [StringComparison]::OrdinalIgnoreCase)) {
    throw "拒绝使用文件系统根目录作为输出目录：$resolvedOut"
}
if ([string]::Equals($resolvedOut.TrimEnd('\', '/'), $resolvedRoot.TrimEnd('\', '/'), [StringComparison]::OrdinalIgnoreCase)) {
    throw "拒绝使用仓库根目录作为输出目录：$resolvedOut"
}

Write-Output "=== 构建 ModularShell 独立版 v$shellVersion ($Configuration) ==="
& dotnet build $solution -c $Configuration
if ($LASTEXITCODE -ne 0) {
    throw "dotnet build 失败（退出码 $LASTEXITCODE）。"
}

if (-not $SkipTests) {
    Write-Output "=== 运行独立版单元测试 ($Configuration) ==="
    & dotnet test $solution -c $Configuration --no-build
    if ($LASTEXITCODE -ne 0) {
        throw "dotnet test 失败（退出码 $LASTEXITCODE）。"
    }
}

# 清空输出目录，避免历史残留或非白名单文件混入独立发布包。
if (Test-Path -LiteralPath $resolvedOut) {
    Get-ChildItem -LiteralPath $resolvedOut -Force | Remove-Item -Recurse -Force
} else {
    New-Item -ItemType Directory -Force -Path $resolvedOut | Out-Null
}

# 白名单映射：相对路径（POSIX 斜杠） -> 源文件绝对路径
$files = [ordered]@{}

function Add-WhitelistFile {
    param(
        [string]$RelativePath,
        [string]$SourcePath
    )

    $normalizedRel = $RelativePath.Replace('\', '/').TrimStart('/')
    if ([string]::IsNullOrWhiteSpace($normalizedRel)) {
        throw '白名单相对路径不能为空。'
    }
    if ([IO.Path]::GetFileName($normalizedRel) -ieq 'Playnite.SDK.dll') {
        throw '禁止向独立发布包打包 Playnite.SDK.dll。'
    }
    if (-not (Test-Path -LiteralPath $SourcePath -PathType Leaf)) {
        throw "缺少必需的构建产物或资源文件：$SourcePath（目标：$normalizedRel）"
    }
    $files[$normalizedRel] = [IO.Path]::GetFullPath($SourcePath)
}

function Resolve-AppHostPath {
    param(
        [string]$BinDirectory,
        [string]$AssemblyBaseName
    )

    $exePath = Join-Path $BinDirectory ($AssemblyBaseName + '.exe')
    if (Test-Path -LiteralPath $exePath -PathType Leaf) {
        return $exePath
    }

    $unixHostPath = Join-Path $BinDirectory $AssemblyBaseName
    if (Test-Path -LiteralPath $unixHostPath -PathType Leaf) {
        return $unixHostPath
    }

    throw "未找到可执行宿主文件：$exePath 或 $unixHostPath"
}

function Resolve-PythonCommand {
    foreach ($candidate in @('python', 'python3', 'py')) {
        $cmd = Get-Command $candidate -ErrorAction SilentlyContinue
        if ($null -ne $cmd) {
            return $candidate
        }
    }
    throw '未找到 Python 解释器（python / python3 / py），无法生成主题音效。'
}

function Resolve-NuGetPackageFile {
    param(
        [string]$ProjectDir,
        [string]$PackageId,
        [string]$TargetFileName,
        [string[]]$PreferredRids = @('win-x64', 'win')
    )

    $assetsPath = [IO.Path]::Combine($ProjectDir, 'obj', 'project.assets.json')
    if (-not (Test-Path -LiteralPath $assetsPath -PathType Leaf)) {
        throw "缺少 NuGet 资产清单：$assetsPath"
    }

    $assets = Get-Content -LiteralPath $assetsPath -Raw | ConvertFrom-Json
    $packageFolders = @($assets.packageFolders.PSObject.Properties | ForEach-Object { $_.Name })
    $libraryEntry = $assets.libraries.PSObject.Properties | Where-Object {
        $_.Name -like "$PackageId/*" -and $_.Value.type -eq 'package'
    } | Select-Object -First 1

    if ($null -eq $libraryEntry) {
        throw "在 $assetsPath 中未找到 NuGet 包：$PackageId"
    }

    $packageKey = $libraryEntry.Name
    $packageRelRoot = $libraryEntry.Value.path.Replace('/', [IO.Path]::DirectorySeparatorChar)

    $candidateRelPaths = New-Object System.Collections.Generic.List[string]
    foreach ($targetProp in $assets.targets.PSObject.Properties) {
        $pkgTarget = $targetProp.Value.PSObject.Properties | Where-Object { $_.Name -ieq $packageKey } | Select-Object -First 1
        if ($null -eq $pkgTarget) { continue }

        if ($null -ne $pkgTarget.Value.runtimeTargets) {
            foreach ($rid in $PreferredRids) {
                foreach ($rt in $pkgTarget.Value.runtimeTargets.PSObject.Properties) {
                    if ($rt.Value.rid -ieq $rid -and ([IO.Path]::GetFileName($rt.Name) -ieq $TargetFileName)) {
                        $candidateRelPaths.Add($rt.Name)
                    }
                }
            }
        }

        if ($null -ne $pkgTarget.Value.runtime) {
            foreach ($rt in $pkgTarget.Value.runtime.PSObject.Properties) {
                if ([IO.Path]::GetFileName($rt.Name) -ieq $TargetFileName) {
                    $candidateRelPaths.Add($rt.Name)
                }
            }
        }
    }

    if ($candidateRelPaths.Count -eq 0) {
        $candidateRelPaths.Add($TargetFileName)
    }

    foreach ($rel in $candidateRelPaths) {
        $relOs = $rel.Replace('/', [IO.Path]::DirectorySeparatorChar)
        foreach ($folder in $packageFolders) {
            $full = [IO.Path]::Combine($folder, $packageRelRoot, $relOs)
            if (Test-Path -LiteralPath $full -PathType Leaf) {
                return [IO.Path]::GetFullPath($full)
            }
        }
    }

    throw "无法在已恢复的 NuGet 包 $packageKey 中定位文件：$TargetFileName"
}

# 1. 主程序（Shell.Standalone.App）及共享托管依赖
$appProjectDir = [IO.Path]::Combine($root, 'standalone', 'Shell.Standalone.App')
$appBin = [IO.Path]::Combine($appProjectDir, 'bin', $Configuration, 'net8.0-windows')
Add-WhitelistFile 'Shell.Standalone.App.exe' (Resolve-AppHostPath $appBin 'Shell.Standalone.App')
foreach ($name in @(
    'Shell.Standalone.App.dll',
    'Shell.Standalone.App.runtimeconfig.json',
    'Shell.Standalone.App.deps.json',
    'Shell.Contracts.dll',
    'Shell.Core.dll',
    'Shell.Standalone.Core.dll'
)) {
    Add-WhitelistFile $name (Join-Path $appBin $name)
}
Add-WhitelistFile 'System.IO.Pipes.AccessControl.dll' (Resolve-NuGetPackageFile -ProjectDir $appProjectDir -PackageId 'System.IO.Pipes.AccessControl' -TargetFileName 'System.IO.Pipes.AccessControl.dll')

# 2. 独立快捷面板（Shell.QuickPanel）
$panelBin = [IO.Path]::Combine($root, 'standalone', 'Shell.QuickPanel', 'bin', $Configuration, 'net8.0-windows')
Add-WhitelistFile 'Shell.QuickPanel.exe' (Resolve-AppHostPath $panelBin 'Shell.QuickPanel')
foreach ($name in @(
    'Shell.QuickPanel.dll',
    'Shell.QuickPanel.runtimeconfig.json',
    'Shell.QuickPanel.deps.json'
)) {
    Add-WhitelistFile $name (Join-Path $panelBin $name)
}

# 3. 6 个独立插件目录（各自携带 plugin.json 及必需附属资源）
$pluginSpecs = @(
    @{ Name = 'Demo';         Tfm = 'net8.0';         ExtraAssets = @() },
    @{ Name = 'LocalMusic';   Tfm = 'net8.0-windows'; ExtraAssets = @() },
    @{ Name = 'LocalVideo';   Tfm = 'net8.0';         ExtraAssets = @() },
    @{ Name = 'LocalAssets';  Tfm = 'net8.0';         ExtraAssets = @() },
    @{ Name = 'Achievements'; Tfm = 'net8.0-windows'; ExtraAssets = @('trophies.xaml') },
    @{ Name = 'Emby';         Tfm = 'net8.0-windows'; ExtraAssets = @() }
)

foreach ($spec in $pluginSpecs) {
    $pluginName = $spec.Name
    $pluginBin = [IO.Path]::Combine($root, 'standalone', 'Plugins', $pluginName, 'bin', $Configuration, $spec.Tfm)
    $pluginSourceDir = [IO.Path]::Combine($root, 'plugins', $pluginName)

    Add-WhitelistFile "plugins/$pluginName/$pluginName.dll" (Join-Path $pluginBin "$pluginName.dll")
    Add-WhitelistFile "plugins/$pluginName/plugin.json" (Join-Path $pluginSourceDir 'plugin.json')

    foreach ($extra in $spec.ExtraAssets) {
        Add-WhitelistFile "plugins/$pluginName/$extra" (Join-Path $pluginSourceDir $extra)
    }
}

# LocalAssets 插件非内置 NuGet 运行时依赖
$localAssetsProjectDir = [IO.Path]::Combine($root, 'standalone', 'Plugins', 'LocalAssets')
Add-WhitelistFile 'plugins/LocalAssets/Microsoft.Win32.Registry.dll' (Resolve-NuGetPackageFile -ProjectDir $localAssetsProjectDir -PackageId 'Microsoft.Win32.Registry' -TargetFileName 'Microsoft.Win32.Registry.dll')

# Emby 插件附带非内置 NuGet 依赖、WebView2 托管程序集与 Windows x64 原生 loader
$embyProjectDir = [IO.Path]::Combine($root, 'standalone', 'Plugins', 'Emby')
$embyBin = [IO.Path]::Combine($embyProjectDir, 'bin', $Configuration, 'net8.0-windows')
Add-WhitelistFile 'plugins/Emby/System.Security.Cryptography.ProtectedData.dll' (Resolve-NuGetPackageFile -ProjectDir $embyProjectDir -PackageId 'System.Security.Cryptography.ProtectedData' -TargetFileName 'System.Security.Cryptography.ProtectedData.dll')
Add-WhitelistFile 'plugins/Emby/Microsoft.Web.WebView2.Core.dll' (Join-Path $embyBin 'Microsoft.Web.WebView2.Core.dll')
Add-WhitelistFile 'plugins/Emby/Microsoft.Web.WebView2.Wpf.dll' (Join-Path $embyBin 'Microsoft.Web.WebView2.Wpf.dll')
Add-WhitelistFile 'plugins/Emby/runtimes/win-x64/native/WebView2Loader.dll' ([IO.Path]::Combine($embyBin, 'runtimes', 'win-x64', 'native', 'WebView2Loader.dll'))

$embyLicense = [IO.Path]::Combine($root, 'artifacts', 'plugins', 'Emby', 'WebView2-LICENSE.txt')
if (-not $SkipRuntimeRestore -and $isWindowsHost -and -not (Test-Path -LiteralPath $embyLicense -PathType Leaf)) {
    Write-Output '=== 恢复 WebView2 SDK 与许可声明 ==='
    & (Join-Path $PSScriptRoot 'restore-webview.ps1')
    if ($LASTEXITCODE -ne 0) { throw "restore-webview.ps1 执行失败（退出码 $LASTEXITCODE）。" }
}
if (Test-Path -LiteralPath $embyLicense -PathType Leaf) {
    Add-WhitelistFile 'plugins/Emby/WebView2-LICENSE.txt' $embyLicense
} else {
    Add-WhitelistFile 'plugins/Emby/WebView2-LICENSE.txt' (Resolve-NuGetPackageFile -ProjectDir $embyProjectDir -PackageId 'Microsoft.Web.WebView2' -TargetFileName 'LICENSE.txt')
}

# 4. 主题目录（仅顶层 *.xaml 与 *.json，不混入 PlayniteAchievements 专属模板）
$themesRoot = Join-Path $root 'themes'
foreach ($themeFile in @(Get-ChildItem -LiteralPath $themesRoot -File | Where-Object { $_.Extension -in @('.xaml', '.json') } | Sort-Object Name)) {
    Add-WhitelistFile "themes/$($themeFile.Name)" $themeFile.FullName
}

# 5. 维护脚本白名单
foreach ($scriptName in @('maintenance-ui.ps1', 'cache.ps1', 'assets.ps1', 'config-snapshot.ps1')) {
    Add-WhitelistFile "scripts/$scriptName" ([IO.Path]::Combine($root, 'scripts', $scriptName))
}

# 6. 第三方许可与声明文件
$thirdPartyRoot = Join-Path $root 'third-party'
foreach ($licenseFile in @(Get-ChildItem -LiteralPath $thirdPartyRoot -File -Filter '*.txt' | Sort-Object Name)) {
    Add-WhitelistFile "third-party/$($licenseFile.Name)" $licenseFile.FullName
}
foreach ($docName in @('NOTICE.md', 'THEME-MUSIC.md')) {
    Add-WhitelistFile "third-party/$docName" (Join-Path $thirdPartyRoot $docName)
}

# 7. 原生运行时与主题音频恢复（仅 Windows 且未指定 -SkipRuntimeRestore 时执行）
$runtimeRestored = $false
$expectedRuntimeRelativePaths = New-Object System.Collections.Generic.List[string]

if (-not $SkipRuntimeRestore) {
    if ($isWindowsHost) {
        Write-Output '=== 恢复 Windows x64 原生运行时与主题音频 ==='

        # 7.1 SDL2 x64（直接解压到 $resolvedOut/runtimes/win-x64/native）
        & (Join-Path $PSScriptRoot 'restore-sdl2.ps1') -OutputRoot $resolvedOut
        if ($LASTEXITCODE -ne 0) { throw "restore-sdl2.ps1 执行失败（退出码 $LASTEXITCODE）。" }
        $sdlNativeDir = [IO.Path]::Combine($resolvedOut, 'runtimes', 'win-x64', 'native')
        foreach ($sdlRequired in @('SDL2.dll', 'LICENSE.txt')) {
            $sdlFile = Join-Path $sdlNativeDir $sdlRequired
            if (-not (Test-Path -LiteralPath $sdlFile -PathType Leaf)) {
                throw "SDL2 恢复后缺少文件：$sdlFile"
            }
            $expectedRuntimeRelativePaths.Add("runtimes/win-x64/native/$sdlRequired")
        }

        # 7.2 LibVLC x64（仅提取 x64 根目录与 plugins，排除 x86 子目录）
        & (Join-Path $PSScriptRoot 'restore-video.ps1')
        if ($LASTEXITCODE -ne 0) { throw "restore-video.ps1 执行失败（退出码 $LASTEXITCODE）。" }
        $vlcRuntimeSource = [IO.Path]::Combine($root, 'artifacts', 'plugins', 'LocalVideo', 'runtime')
        $vlcPrefixLen = $vlcRuntimeSource.TrimEnd('\', '/').Length + 1
        foreach ($vlcFile in @(Get-ChildItem -LiteralPath $vlcRuntimeSource -Recurse -File | Sort-Object FullName)) {
            $relVlc = $vlcFile.FullName.Substring($vlcPrefixLen).Replace('\', '/')
            if ($relVlc -like 'x86/*' -or $relVlc -ieq 'x86') {
                continue
            }
            if ($vlcFile.Extension -ne '.dll' -and $vlcFile.Name -ne 'plugins.dat') {
                throw "LibVLC 运行时目录存在非预期文件：$relVlc"
            }
            Add-WhitelistFile "plugins/LocalVideo/runtime/$relVlc" $vlcFile.FullName
        }

        # 7.3 自动素材工具（ffmpeg / ffprobe / node / yt-dlp + 锁定清单）
        & (Join-Path $PSScriptRoot 'restore-media-tools.ps1')
        if ($LASTEXITCODE -ne 0) { throw "restore-media-tools.ps1 执行失败（退出码 $LASTEXITCODE）。" }
        $mediaLockPath = [IO.Path]::Combine($root, 'third-party', 'media-tools.lock.json')
        $mediaTools = Get-Content -LiteralPath $mediaLockPath -Raw | ConvertFrom-Json
        $toolsSourceDir = [IO.Path]::Combine($root, 'artifacts', 'plugins', 'LocalAssets', 'tools')
        foreach ($tool in $mediaTools.tools) {
            $toolPath = Join-Path $toolsSourceDir $tool.name
            if (-not (Test-Path -LiteralPath $toolPath -PathType Leaf)) {
                throw "缺少已恢复的素材工具：$toolPath"
            }
            if ((Get-FileHash -LiteralPath $toolPath -Algorithm SHA256).Hash -ne $tool.sha256) {
                throw "素材工具 SHA-256 校验不匹配：$($tool.name)"
            }
            Add-WhitelistFile "plugins/LocalAssets/tools/$($tool.name)" $toolPath
        }
        Add-WhitelistFile 'plugins/LocalAssets/tools/media-tools.lock.json' $mediaLockPath

        # 7.4 主题背景音乐与合成音效
        & (Join-Path $PSScriptRoot 'restore-theme-music.ps1')
        if ($LASTEXITCODE -ne 0) { throw "restore-theme-music.ps1 执行失败（退出码 $LASTEXITCODE）。" }
        $pythonCmd = Resolve-PythonCommand
        if ($pythonCmd -eq 'py') {
            & py -3 (Join-Path $PSScriptRoot 'generate-audio.py')
        } else {
            & $pythonCmd (Join-Path $PSScriptRoot 'generate-audio.py')
        }
        if ($LASTEXITCODE -ne 0) { throw "主题音频生成失败（退出码 $LASTEXITCODE）。" }

        $audioSourceDir = [IO.Path]::Combine($root, 'artifacts', 'themes', 'audio')
        foreach ($audioName in @('ambient.mp3', 'move.wav', 'switch.wav', 'confirm.wav', 'back.wav', 'startup.wav', 'trophy.wav')) {
            Add-WhitelistFile "themes/audio/$audioName" (Join-Path $audioSourceDir $audioName)
        }

        $runtimeRestored = $true
    } else {
        Write-Warning '当前非 Windows 宿主，跳过 Windows x64 原生运行时与音频恢复（仅组装托管程序集、主题与许可文件）。'
    }
} else {
    # 若本地已预先生成主题音频，在 -SkipRuntimeRestore 模式下按白名单可选带入，缺失不报错。
    $audioSourceDir = [IO.Path]::Combine($root, 'artifacts', 'themes', 'audio')
    if (Test-Path -LiteralPath $audioSourceDir -PathType Container) {
        foreach ($audioName in @('ambient.mp3', 'move.wav', 'switch.wav', 'confirm.wav', 'back.wav', 'startup.wav', 'trophy.wav')) {
            $audioCandidate = Join-Path $audioSourceDir $audioName
            if (Test-Path -LiteralPath $audioCandidate -PathType Leaf) {
                Add-WhitelistFile "themes/audio/$audioName" $audioCandidate
            }
        }
    }
}

# 8. 按白名单逐项复制到 $resolvedOut（校验路径边界）
$resolvedOutWithSep = $resolvedOut
if (-not $resolvedOutWithSep.EndsWith([IO.Path]::DirectorySeparatorChar)) {
    $resolvedOutWithSep += [IO.Path]::DirectorySeparatorChar
}

foreach ($relativePath in $files.Keys) {
    $sourcePath = $files[$relativePath]
    $destinationPath = [IO.Path]::GetFullPath((Join-Path $resolvedOut ($relativePath.Replace('/', [IO.Path]::DirectorySeparatorChar))))
    if (-not $destinationPath.StartsWith($resolvedOutWithSep, [StringComparison]::OrdinalIgnoreCase)) {
        throw "输出文件路径越界：$relativePath"
    }
    $parentDir = Split-Path -Parent $destinationPath
    if (-not (Test-Path -LiteralPath $parentDir -PathType Container)) {
        New-Item -ItemType Directory -Force -Path $parentDir | Out-Null
    }
    Copy-Item -LiteralPath $sourcePath -Destination $destinationPath -Force
}

# 9. 回读组装结果：断言无 Playnite.SDK.dll、全部白名单文件到位并计算 SHA-256 清单
$assembledFiles = @(Get-ChildItem -LiteralPath $resolvedOut -Recurse -File | Where-Object { $_.Name -ine 'standalone-manifest.json' })
$manifestEntries = New-Object System.Collections.Generic.List[object]
$assembledSet = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)

foreach ($item in $assembledFiles) {
    if ($item.Name -ieq 'Playnite.SDK.dll') {
        throw "组装断言失败：产物中禁止包含 Playnite.SDK.dll（发现于 $($item.FullName)）。"
    }
    $rel = $item.FullName.Substring($resolvedOutWithSep.Length).Replace('\', '/')
    [void]$assembledSet.Add($rel)
    $hash = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash
    $manifestEntries.Add([ordered]@{
        path   = $rel
        size   = $item.Length
        sha256 = $hash
    })
}

foreach ($expectedPath in $files.Keys) {
    if (-not $assembledSet.Contains($expectedPath)) {
        throw "组装校验失败：缺少白名单文件 $expectedPath"
    }
}
foreach ($expectedRuntime in $expectedRuntimeRelativePaths) {
    if (-not $assembledSet.Contains($expectedRuntime)) {
        throw "组装校验失败：缺少运行时文件 $expectedRuntime"
    }
}

$sortedEntries = @($manifestEntries | Sort-Object { $_.path })
$manifestObject = [ordered]@{
    schema          = 1
    version         = $shellVersion
    builtAtUtc      = (Get-Date).ToUniversalTime().ToString('o')
    configuration   = $Configuration
    runtimeRestored = $runtimeRestored
    fileCount       = $sortedEntries.Count
    files           = $sortedEntries
}

$manifestJsonPath = Join-Path $resolvedOut 'standalone-manifest.json'
$manifestJson = $manifestObject | ConvertTo-Json -Depth 5
[IO.File]::WriteAllText($manifestJsonPath, $manifestJson + "`n", [System.Text.UTF8Encoding]::new($false))

Write-Output "独立版目录组装完成：$resolvedOut（共 $($sortedEntries.Count) 个文件，runtimeRestored=$runtimeRestored）"
Get-FileHash -LiteralPath $manifestJsonPath -Algorithm SHA256 | Select-Object Hash, Path
