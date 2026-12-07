param([string]$OutputRoot = '')
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if ([string]::IsNullOrWhiteSpace($OutputRoot)) { $OutputRoot = Join-Path $root 'artifacts\standalone' }
$dir = Join-Path $OutputRoot 'tools'
$target = Join-Path $dir 'yt-dlp.exe'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
function Test-Amd64([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { return $false }
    try {
        $stream = [IO.File]::OpenRead($Path)
        $reader = New-Object IO.BinaryReader($stream)
        try {
            if ($stream.Length -lt 64 -or $reader.ReadUInt16() -ne 0x5A4D) { return $false }
            $stream.Position = 0x3c
            $offset = $reader.ReadInt32()
            if ($offset -lt 0 -or $offset + 6 -gt $stream.Length) { return $false }
            $stream.Position = $offset
            return $reader.ReadUInt32() -eq 0x4550 -and $reader.ReadUInt16() -eq 0x8664
        } finally { $reader.Dispose(); $stream.Dispose() }
    } catch { return $false }
}
if (Test-Amd64 $target) { Write-Output "yt-dlp 已准备：$target"; return }
$local = Join-Path $env:USERPROFILE 'Downloads\yt-dlp.exe'
$temp = Join-Path $dir ('.yt-dlp-' + [guid]::NewGuid().ToString('N') + '.tmp')
try {
    if (Test-Amd64 $local) { Copy-Item -LiteralPath $local -Destination $temp }
    else { Invoke-WebRequest -Uri 'https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe' -OutFile $temp }
    if (-not (Test-Amd64 $temp)) { throw 'yt-dlp 不是有效的 AMD64 PE 文件。' }
    Move-Item -LiteralPath $temp -Destination $target -Force
} finally { if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp -Force } }
Write-Output "yt-dlp 已准备：$target"
