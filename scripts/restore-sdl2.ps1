param(
    [string]$OutputRoot = ''
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$cache = [IO.Path]::Combine($root, 'artifacts', 'dependencies')
$version = '2.32.4'
$archiveName = "SDL2-$version-win32-x64.zip"
$archive = Join-Path $cache $archiveName
$url = "https://github.com/libsdl-org/SDL/releases/download/release-$version/$archiveName"
$expectedHash = '5042206570630DBF96C2E2A05938AD9B5708499694ECEBA0F3BE9DFBEEC7B868'

$targetBase = if ([string]::IsNullOrWhiteSpace($OutputRoot)) {
    [IO.Path]::Combine($root, 'artifacts', 'standalone')
} else {
    $OutputRoot
}
$nativeDir = [IO.Path]::Combine($targetBase, 'runtimes', 'win-x64', 'native')
New-Item -ItemType Directory -Force $cache, $nativeDir | Out-Null

# 锁定官方 libsdl-org/SDL Windows x64 发行包版本与 SHA-256，不追随 latest。
if (-not (Test-Path -LiteralPath $archive)) {
    Invoke-WebRequest -Uri $url -OutFile $archive
}
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $expectedHash) {
    throw "SDL2 $version 压缩包 SHA-256 校验失败。"
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
$resolvedNativeDir = [IO.Path]::GetFullPath($nativeDir)
if (-not $resolvedNativeDir.EndsWith([IO.Path]::DirectorySeparatorChar)) {
    $resolvedNativeDir += [IO.Path]::DirectorySeparatorChar
}

$extractedDll = $false
$extractedLicense = $false
$extractedReadme = $false
$zip = [IO.Compression.ZipFile]::OpenRead($archive)
try {
    foreach ($entry in $zip.Entries) {
        $entryName = [IO.Path]::GetFileName($entry.FullName)
        if ([string]::IsNullOrWhiteSpace($entryName)) { continue }

        if ($entryName -ieq 'SDL2.dll' -or $entryName -ieq 'LICENSE.txt' -or $entryName -ieq 'README-SDL.txt') {
            $destination = [IO.Path]::GetFullPath((Join-Path $nativeDir $entryName))
            if (-not $destination.StartsWith($resolvedNativeDir, [StringComparison]::OrdinalIgnoreCase)) {
                throw 'SDL2 原生依赖路径越界。'
            }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $destination, $true)
            if ($entryName -ieq 'SDL2.dll') { $extractedDll = $true }
            if ($entryName -ieq 'LICENSE.txt') { $extractedLicense = $true }
            if ($entryName -ieq 'README-SDL.txt') { $extractedReadme = $true }
        }
    }
} finally {
    $zip.Dispose()
}

$dllPath = Join-Path $nativeDir 'SDL2.dll'
$licensePath = Join-Path $nativeDir 'LICENSE.txt'
$readmePath = Join-Path $nativeDir 'README-SDL.txt'

# 官方 SDL2 win32-x64 发行包随附 README-SDL.txt（内含 zlib 许可说明），同步输出为 LICENSE.txt 并清理冗余原文件。
if (-not $extractedLicense -and $extractedReadme -and (Test-Path -LiteralPath $readmePath)) {
    Copy-Item -LiteralPath $readmePath -Destination $licensePath -Force
}
if (Test-Path -LiteralPath $readmePath -PathType Leaf) {
    Remove-Item -LiteralPath $readmePath -Force
}

if (-not $extractedDll -or -not (Test-Path -LiteralPath $dllPath)) {
    throw "SDL2.dll 未成功解压到 $dllPath"
}
if (-not (Test-Path -LiteralPath $licensePath)) {
    throw "LICENSE.txt 未成功生成到 $licensePath"
}

Write-Output "SDL2 $version win-x64 运行时已准备：$nativeDir"
