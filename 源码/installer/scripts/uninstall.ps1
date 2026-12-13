param(
    [string]$InstallDir = $PSScriptRoot,
    [switch]$Quiet,
    [switch]$AllUsers
)

$ErrorActionPreference = 'Continue'

$product = 'Nocturne Studio'
$productKey = 'NocturneStudio'

if (-not (Test-Path -LiteralPath $InstallDir)) { return }
$dir = (Resolve-Path -LiteralPath $InstallDir).Path
$bin = Join-Path $dir 'bin'

function Say([string]$msg) { if (-not $Quiet) { Write-Host $msg } }

Say "正在卸载 $product：$dir"

# 关掉可能还开着的 IDE，否则删不掉 exe
Get-Process -Name 'antumbra','facula' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -like "$dir*" } | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300

# 开始菜单（两个作用域都扫：从按用户装迁移到整机装的机器上两边可能都留了壳）
foreach ($root in @(
    (Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs'),
    (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs')
)) {
    $startMenu = Join-Path $root $product
    if (Test-Path -LiteralPath $startMenu) {
        Remove-Item -LiteralPath $startMenu -Recurse -Force -ErrorAction SilentlyContinue
    }
}

# 桌面快捷方式（公共桌面 + 当前用户桌面）
foreach ($desk in @((Join-Path $env:PUBLIC 'Desktop'), [Environment]::GetFolderPath('Desktop'))) {
    if (-not $desk) { continue }
    $link = Join-Path $desk "$product.lnk"
    if (Test-Path -LiteralPath $link) {
        Remove-Item -LiteralPath $link -Force -ErrorAction SilentlyContinue
    }
}

# PATH：哪个作用域里有就清哪个
foreach ($scope in @('Machine', 'User')) {
    $current = [Environment]::GetEnvironmentVariable('Path', $scope)
    if (-not $current) { continue }
    $parts = $current -split ';' | Where-Object { $_ -ne '' -and $_ -ne $bin }
    if (($parts -join ';') -ne $current) {
        [Environment]::SetEnvironmentVariable('Path', ($parts -join ';'), $scope)
        Say "已从 $scope PATH 移除 $bin"
    }
}

# 卸载登记项：只删指向本目录的那些，避免误伤另一份并存安装
foreach ($root in @(
    'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
)) {
    $key = Join-Path $root $productKey
    if (-not (Test-Path -LiteralPath $key)) { continue }
    $loc = (Get-ItemProperty -Path $key -ErrorAction SilentlyContinue).InstallLocation
    if (-not $loc -or $loc -eq $dir) {
        Remove-Item -LiteralPath $key -Recurse -Force -ErrorAction SilentlyContinue
        Say "已移除卸载登记项（$root）"
    }
}

Say "删除安装目录…"
# 脚本自己就在这个目录里，直接删会失败：交给一个延迟的 cmd。
$cmd = "timeout /t 2 >nul & rmdir /s /q `"$dir`""
Start-Process -FilePath $env:ComSpec -ArgumentList '/c', $cmd -WindowStyle Hidden

Say "$product 已卸载。"
