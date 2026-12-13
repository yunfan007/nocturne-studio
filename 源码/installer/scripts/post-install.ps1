param(
    [string]$InstallDir = $PSScriptRoot,
    [switch]$AllUsers,
    [switch]$NoPath,
    [switch]$NoShortcuts
)

$ErrorActionPreference = 'Stop'

# 显示名带空格，注册表键与目录名不带（避免脚本里到处转义）
$product = 'Nocturne Studio'
$productKey = 'NocturneStudio'
$version = '1.1.2'
$publisher = 'Yunfan Bai'

$dir = (Resolve-Path -LiteralPath $InstallDir).Path
$bin = Join-Path $dir 'bin'
$pnb = Join-Path $bin 'pnb.exe'
$kc = Join-Path $bin 'kc.exe'
$ide = Join-Path $bin 'antumbra.exe'
$facula = Join-Path $bin 'facula.exe'
$uninstaller = Join-Path $dir 'uninstall.ps1'
$spec = Join-Path $dir 'docs\Penumbra-语言规范-v1.0.pdf'
$tutorial = Join-Path $dir 'docs\教程.md'

if (-not (Test-Path -LiteralPath $pnb)) { throw "安装目录里没有 bin\pnb.exe：$dir" }

# 整机安装（管理员）与按用户安装只差三处：快捷方式位置、PATH 作用域、卸载项根键
if ($AllUsers) {
    $startMenuRoot = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs'
    $desktop = Join-Path $env:PUBLIC 'Desktop'
    $pathScope = 'Machine'
    $uninstallRoot = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
} else {
    $startMenuRoot = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
    $desktop = [Environment]::GetFolderPath('Desktop')
    $pathScope = 'User'
    $uninstallRoot = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
}

if (-not $NoShortcuts) {
    $shell = New-Object -ComObject WScript.Shell

    function New-Link([string]$linkPath, [string]$target, [string]$arguments = '', [string]$icon = '') {
        $parent = Split-Path -Parent $linkPath
        if (-not (Test-Path -LiteralPath $parent)) { New-Item -ItemType Directory -Path $parent -Force | Out-Null }
        $sc = $shell.CreateShortcut($linkPath)
        $sc.TargetPath = $target
        if ($arguments) { $sc.Arguments = $arguments }
        if ($icon) { $sc.IconLocation = $icon }
        $sc.WorkingDirectory = Split-Path -Parent $target
        $sc.Description = "$product $version"
        $sc.Save()
    }

    $startMenu = Join-Path $startMenuRoot $product
    New-Link (Join-Path $startMenu "$product.lnk") $ide
    if (Test-Path -LiteralPath $facula) {
        New-Link (Join-Path $startMenu "Facula 文件管理器.lnk") $facula
    }
    New-Link (Join-Path $startMenu "命令行 (pnb · Penumbra).lnk") $env:ComSpec "/k `"$pnb`" --help" $pnb
    if (Test-Path -LiteralPath $kc) {
        New-Link (Join-Path $startMenu "命令行 (kc · Krait).lnk") $env:ComSpec "/k `"$kc`" --help" $kc
    }
    if (Test-Path -LiteralPath $spec) {
        New-Link (Join-Path $startMenu "语言规范 v1.0.lnk") $spec
    }
    if (Test-Path -LiteralPath $tutorial) {
        New-Link (Join-Path $startMenu "新手教程.lnk") $tutorial
    }

    $ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $uninstallArgs = "-NoProfile -ExecutionPolicy Bypass -File `"$uninstaller`" -InstallDir `"$dir`""
    if ($AllUsers) { $uninstallArgs += ' -AllUsers' }
    New-Link (Join-Path $startMenu "卸载 $product.lnk") $ps $uninstallArgs $uninstaller

    New-Link (Join-Path $desktop "$product.lnk") $ide

    Write-Host "已创建快捷方式（$startMenuRoot）"
}

if (-not $NoPath) {
    $current = [Environment]::GetEnvironmentVariable('Path', $pathScope)
    if ($null -eq $current) { $current = '' }
    $parts = $current -split ';' | Where-Object { $_ -ne '' }
    if ($parts -notcontains $bin) {
        $newPath = (@($parts) + $bin) -join ';'
        [Environment]::SetEnvironmentVariable('Path', $newPath, $pathScope)
        Write-Host "已把 $bin 加入 $pathScope PATH（新开的终端生效）"
    } else {
        Write-Host "PATH 里已经有 $bin"
    }
}

$uninstallKey = Join-Path $uninstallRoot $productKey
if (-not (Test-Path -LiteralPath $uninstallKey)) { New-Item -Path $uninstallKey -Force | Out-Null }
$ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$sizeKb = [int]((Get-ChildItem -LiteralPath $dir -Recurse -File | Measure-Object -Property Length -Sum).Sum / 1KB)

$uninstallString = "`"$ps`" -NoProfile -ExecutionPolicy Bypass -File `"$uninstaller`" -InstallDir `"$dir`""
if ($AllUsers) { $uninstallString += ' -AllUsers' }

$values = @{
    DisplayName          = "$product $version"
    DisplayVersion       = $version
    Publisher            = $publisher
    InstallLocation      = $dir
    DisplayIcon          = $ide
    UninstallString      = $uninstallString
    QuietUninstallString = "$uninstallString -Quiet"
    InstallDate          = (Get-Date).ToString('yyyyMMdd')
    EstimatedSize        = $sizeKb
    NoModify             = 1
    NoRepair             = 1
}
foreach ($name in $values.Keys) {
    $value = $values[$name]
    $type = 'String'
    if ($value -is [int]) { $type = 'DWord' }
    New-ItemProperty -Path $uninstallKey -Name $name -Value $value -PropertyType $type -Force | Out-Null
}

Write-Host "已注册卸载入口：设置 → 应用 → $product"

# 从按用户安装迁移过来时，旧的 HKCU 登记项会和新项重复；这里只清登记项，不动旧文件。
if ($AllUsers) {
    $legacyKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\NocturneStudio'
    if (Test-Path -LiteralPath $legacyKey) {
        $legacyDir = (Get-ItemProperty -Path $legacyKey -ErrorAction SilentlyContinue).InstallLocation
        if ($legacyDir -and ($legacyDir -ne $dir)) {
            Remove-Item -LiteralPath $legacyKey -Recurse -Force -ErrorAction SilentlyContinue
            Write-Host "已移除旧的按用户卸载登记项（$legacyDir）"
        }
    }
}
