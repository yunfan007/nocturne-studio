#Requires -Version 5.1
<#
.SYNOPSIS
    Nocturne Studio 统一构建脚本：标准流程一次全编，产出安装包与干净的 Studio 目录；也可按需单编（仅供调试）。

.DESCRIPTION
    源码与产物严格分离：
        源码\        —— 只有源码、文档源码、构建脚本
        构建\        —— target、bin、Studio、发行、stage、日志
    本脚本不会在源码树里留下任何编译产物。

    标准流程（-All，推荐）：
        编译全部组件 → 打单文件安装包 → 按安装后的真实布局整理出 构建\Studio
        → 自检各组件位置与运行连接 → 删除 target / stage / bin 等中间目录。
        最后只留下可直接运行、可直接拷走的 Studio。

    单编（-Components ...，仅供调试）：
        产物只进 构建\bin，不整理 Studio、不清 target，也不保证组件齐全。

    可单独或组合编译的组件：
        pnb        Penumbra 编译器与 VM（pnb.exe + pnb_runtime.dll）
        antumbra   Antumbra IDE（antumbra.exe）
        facula     Facula 文件管理器（facula.exe）
        krait      Krait 编译器与包管理器（kc.exe、molt.exe）
        installer  单文件安装包（自动带上 pnb / antumbra，缺谁补谁）

.PARAMETER Components
    要编译的组件，逗号分隔或数组。可用别名：penumbra、ide、studio、filemanager、kc、setup、package、all。

.PARAMETER All
    等价于 -Components all：全部编译并打安装包。

.PARAMETER Configuration
    Release（默认）或 Debug。

.PARAMETER Version
    安装包版本号，默认读 源码\Cargo.toml 的 version。

.PARAMETER Clean
    编译前清空对应组件的 target 目录（全量重编）。

.PARAMETER KeepStage
    打包后保留 构建\stage 目录，便于检查安装包内容（默认打完即删）。

.PARAMETER Menu
    打开键盘选择界面（↑↓ 移动、空格勾选、Enter 开始）。不带任何组件参数运行时默认也会打开。

.PARAMETER List
    只列出组件与产物，不编译。

.EXAMPLE
    .\build.ps1

.EXAMPLE
    .\build.ps1 -Menu -Components pnb,krait

.EXAMPLE
    .\build.ps1 -List

.EXAMPLE
    .\build.ps1 -Components pnb,krait

.EXAMPLE
    .\build.ps1 -All

.EXAMPLE
    .\build.ps1 -Components installer -Version 1.2.0

.NOTES
    需要 Rust 工具链（cargo 在 PATH 中）。脚本可重复执行，增量编译。
#>
[CmdletBinding()]
param(
    [string[]]$Components = @(),
    [switch]$All,
    [ValidateSet('Release', 'Debug')]
    [string]$Configuration = 'Release',
    [string]$Version = '',
    [switch]$Clean,
    [switch]$KeepStage,
    [switch]$Menu,
    [switch]$List
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

# cargo / rustc 的输出是 UTF-8，控制台默认代码页会把中文显示成乱码
try {
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
    $OutputEncoding = [System.Text.Encoding]::UTF8
} catch { }

# ---------------------------------------------------------------- 路径
# 纪律：脚本里不写任何绝对路径。入口只做一次定位（脚本所在目录），
# 随即把工作目录切到项目根，之后一律用 源码\、构建\ 这样的相对路径。

$SourceRootAbs = $PSScriptRoot
if (-not $SourceRootAbs) { $SourceRootAbs = (Get-Location).Path }

$ProjectRoot = Split-Path -Parent $SourceRootAbs
Push-Location -LiteralPath $ProjectRoot

$SourceRoot = '源码'
$BuildRoot = '构建'
$BinDir = Join-Path $BuildRoot 'bin'
$DistDir = Join-Path $BuildRoot '发行'
$StageDir = Join-Path $BuildRoot 'stage'
$StudioDir = Join-Path $BuildRoot 'Studio'
$LogDir = Join-Path $BuildRoot 'logs'

$MainTarget = Join-Path $BuildRoot 'target'
$KraitTarget = Join-Path $BuildRoot 'krait\target'
$FaculaTarget = Join-Path $BuildRoot 'facula\target'
$InstallerTarget = Join-Path $BuildRoot 'installer\target'

$MainCargo = Join-Path $SourceRoot 'Cargo.toml'
$KraitCargo = Join-Path $SourceRoot 'krait\Cargo.toml'
$FaculaCargo = Join-Path $SourceRoot 'apps\facula\Cargo.toml'
$InstallerCargo = Join-Path $SourceRoot 'installer\Cargo.toml'

$ProfileDir = if ($Configuration -eq 'Release') { 'release' } else { 'debug' }

# ---------------------------------------------------------------- 组件表

$ComponentTable = [ordered]@{
    pnb       = @{ Title = 'Penumbra 编译器 / VM'; Outputs = @('pnb.exe', 'pnb_runtime.dll') }
    antumbra  = @{ Title = 'Antumbra IDE'; Outputs = @('antumbra.exe', 'pnb_runtime.dll') }
    facula    = @{ Title = 'Facula 文件管理器'; Outputs = @('facula.exe') }
    krait     = @{ Title = 'Krait 编译器 / 包管理器'; Outputs = @('kc.exe', 'molt.exe') }
    installer = @{ Title = '单文件安装包'; Outputs = @('NocturneStudio-<版本>-Setup.exe') }
}

$BuildOrder = @('pnb', 'antumbra', 'facula', 'krait', 'installer')

$Aliases = @{
    'pnb'         = 'pnb'
    'penumbra'    = 'pnb'
    'compiler'    = 'pnb'
    'antumbra'    = 'antumbra'
    'ide'         = 'antumbra'
    'studio'      = 'antumbra'
    'facula'      = 'facula'
    'filemanager' = 'facula'
    'krait'       = 'krait'
    'kc'          = 'krait'
    'molt'        = 'krait'
    'installer'   = 'installer'
    'setup'       = 'installer'
    'package'     = 'installer'
    'all'         = 'all'
}

# ---------------------------------------------------------------- 输出小工具

$script:StepIndex = 0
$script:StepTotal = 0
$script:StartTime = Get-Date
$script:Results = New-Object System.Collections.ArrayList

function Write-Banner {
    Write-Host ''
    Write-Host '  Nocturne Studio · 构建' -ForegroundColor White
    Write-Host ('  源码  {0}' -f $SourceRoot) -ForegroundColor DarkGray
    Write-Host ('  产物  {0}' -f $BuildRoot) -ForegroundColor DarkGray
    Write-Host ('  配置  {0}   组件  {1}' -f $Configuration, ($script:Selected -join ', ')) -ForegroundColor DarkGray
    Write-Host ''
}

function Write-Step([string]$Message) {
    $script:StepIndex++
    $head = if ($script:StepTotal -gt 0) { '[{0}/{1}]' -f $script:StepIndex, $script:StepTotal } else { '[·]' }
    Write-Host ''
    Write-Host ('{0} {1}' -f $head, $Message) -ForegroundColor Cyan
}

function Write-Detail([string]$Message) { Write-Host ('      {0}' -f $Message) -ForegroundColor DarkGray }
function Write-Ok([string]$Message) { Write-Host ('      ✓ {0}' -f $Message) -ForegroundColor Green }
function Write-Warn([string]$Message) { Write-Host ('      ! {0}' -f $Message) -ForegroundColor Yellow }
function Write-Err([string]$Message) { Write-Host ('      × {0}' -f $Message) -ForegroundColor Red }

function Format-Size([long]$Bytes) {
    if ($Bytes -ge 1GB) { return ('{0:N2} GB' -f ($Bytes / 1GB)) }
    if ($Bytes -ge 1MB) { return ('{0:N1} MB' -f ($Bytes / 1MB)) }
    if ($Bytes -ge 1KB) { return ('{0:N0} KB' -f ($Bytes / 1KB)) }
    return ('{0} B' -f $Bytes)
}

function Format-Duration([TimeSpan]$Span) {
    if ($Span.TotalMinutes -ge 1) { return ('{0:N0} 分 {1:N0} 秒' -f [Math]::Floor($Span.TotalMinutes), $Span.Seconds) }
    return ('{0:N0} 秒' -f $Span.TotalSeconds)
}

function Fail([string]$Message) {
    Write-Err $Message
    Write-Host ''
    Write-Host ('构建失败，日志：{0}' -f $script:LogPath) -ForegroundColor Red
    exit 1
}

# ---------------------------------------------------------------- 参数归一

function Resolve-Components {
    $wanted = New-Object System.Collections.Generic.List[string]
    foreach ($raw in $Components) {
        foreach ($piece in ($raw -split '[,;，、\s]+')) {
            $name = $piece.Trim().ToLowerInvariant()
            if (-not $name) { continue }
            if (-not $Aliases.ContainsKey($name)) {
                Fail ("未知组件：{0}。可选：{1}，或 all。" -f $piece, (($BuildOrder) -join '、'))
            }
            $mapped = $Aliases[$name]
            if ($mapped -eq 'all') {
                foreach ($c in $BuildOrder) { if (-not $wanted.Contains($c)) { $wanted.Add($c) } }
            } elseif (-not $wanted.Contains($mapped)) {
                $wanted.Add($mapped)
            }
        }
    }
    return , $wanted
}

if ($List) {
    Write-Host ''
    Write-Host '可用组件：' -ForegroundColor White
    foreach ($key in $BuildOrder) {
        $item = $ComponentTable[$key]
        Write-Host ('  {0,-10} {1}' -f $key, $item.Title) -ForegroundColor Cyan
        Write-Host ('  {0,-10} 产物：{1}' -f '', ($item.Outputs -join '、')) -ForegroundColor DarkGray
    }
    Write-Host ''
    Write-Host '示例：.\build.ps1 -Components pnb,krait' -ForegroundColor DarkGray
    Write-Host '      .\build.ps1 -All' -ForegroundColor DarkGray
    Write-Host ''
    exit 0
}

function Test-InteractiveConsole {
    if (-not [Environment]::UserInteractive) { return $false }
    try {
        if ([Console]::IsInputRedirected -or [Console]::IsOutputRedirected) { return $false }
    } catch { return $false }
    return $true
}

function Invoke-ComponentMenu {
    param([string[]]$Preselect = @())

    $keys = @($BuildOrder)
    $checked = @{}
    foreach ($k in $keys) { $checked[$k] = $false }
    foreach ($k in $Preselect) { if ($checked.ContainsKey($k)) { $checked[$k] = $true } }
    if (-not ($checked.Values -contains $true)) {
        foreach ($k in $keys) { $checked[$k] = $true }
    }

    $cursor = 0
    $cfg = $Configuration
    $doClean = [bool]$Clean
    $notice = ''
    $top = [Console]::CursorTop
    $esc = [char]27

    function Write-Row($segments) {
        foreach ($seg in $segments) {
            Write-Host $seg.T -NoNewline -ForegroundColor $seg.C
        }
        Write-Host ("{0}[K" -f $esc) -NoNewline
        Write-Host ''
    }

    while ($true) {
        [Console]::SetCursorPosition(0, $top)
        Write-Row @(@{ T = ''; C = 'White' })
        Write-Row @(@{ T = '  Nocturne Studio · 构建'; C = 'White' })
        Write-Row @(@{ T = '  选择要编译的组件，Enter 开始'; C = 'DarkGray' })
        Write-Row @(@{ T = ''; C = 'White' })

        for ($i = 0; $i -lt $keys.Count; $i++) {
            $key = $keys[$i]
            $isCursor = ($i -eq $cursor)
            $segments = @()
            $segments += @{ T = if ($isCursor) { '  ▸ ' } else { '    ' }; C = if ($isCursor) { 'Yellow' } else { 'DarkGray' } }
            $segments += @{ T = if ($checked[$key]) { '[x] ' } else { '[ ] ' }; C = if ($checked[$key]) { 'Green' } else { 'DarkGray' } }
            $segments += @{ T = ('{0} ' -f ($i + 1)); C = 'DarkGray' }
            $segments += @{ T = $ComponentTable[$key].Title; C = if ($isCursor) { 'Yellow' } else { 'White' } }
            $segments += @{ T = ('   ·   ' + ($ComponentTable[$key].Outputs -join '、')); C = 'DarkGray' }
            Write-Row $segments
        }

        Write-Row @(@{ T = ''; C = 'White' })
        Write-Row @(@{ T = '  ' + ('─' * 46); C = 'DarkGray' })
        Write-Row @(
            @{ T = '  配置        '; C = 'DarkGray' },
            @{ T = $cfg; C = 'Cyan' },
            @{ T = '   （C 切换 Release / Debug）'; C = 'DarkGray' }
        )
        Write-Row @(
            @{ T = '  全量重编    '; C = 'DarkGray' },
            @{ T = $(if ($doClean) { '开' } else { '关' }); C = 'Cyan' },
            @{ T = '   （L 切换：先清空 target）'; C = 'DarkGray' }
        )
        Write-Row @(@{ T = ''; C = 'White' })
        Write-Row @(
            @{ T = '  ↑↓ 移动   空格 勾选   1-5 快速勾选   A 全选   N 清空'; C = 'Gray' }
        )
        Write-Row @(
            @{ T = '  Enter 开始   Q 退出'; C = 'Gray' }
        )
        Write-Row @(@{ T = ''; C = 'White' })
        if ($notice) {
            Write-Row @(@{ T = ('  ! ' + $notice); C = 'Yellow' })
        } else {
            Write-Row @(@{ T = '  推荐 A 全选：一次全编 → 安装包 → 整理 Studio → 清中间目录'; C = 'Green' })
            Write-Row @(@{ T = '  只勾部分组件属于调试用法，产物不完整，不整理 Studio'; C = 'DarkGray' })
        }

        $keyInfo = [Console]::ReadKey($true)
        $notice = ''

        switch ($keyInfo.Key) {
            'UpArrow'   { $cursor = ($cursor - 1 + $keys.Count) % $keys.Count }
            'DownArrow' { $cursor = ($cursor + 1) % $keys.Count }
            'Spacebar'  { $checked[$keys[$cursor]] = -not $checked[$keys[$cursor]] }
            'Enter' {
                if ($checked.Values -contains $true) {
                    $picked = @($keys | Where-Object { $checked[$_] })
                    Write-Host ''
                    return @{ Components = $picked; Configuration = $cfg; Clean = $doClean }
                }
                $notice = '至少勾选一个组件。'
            }
            'Escape' { Write-Host ''; exit 0 }
            default {
                $ch = [string]$keyInfo.KeyChar
                switch -Regex ($ch) {
                    '^[qQ]$' { Write-Host ''; exit 0 }
                    '^[aA]$' { foreach ($k in $keys) { $checked[$k] = $true } }
                    '^[nN]$' { foreach ($k in $keys) { $checked[$k] = $false } }
                    '^[cC]$' { $cfg = if ($cfg -eq 'Release') { 'Debug' } else { 'Release' } }
                    '^[lL]$' { $doClean = -not $doClean }
                    '^[1-5]$' {
                        $idx = [int]$ch - 1
                        if ($idx -lt $keys.Count) { $checked[$keys[$idx]] = -not $checked[$keys[$idx]]; $cursor = $idx }
                    }
                }
            }
        }
    }
}

if ($All -and $Components.Count -gt 0) {
    Write-Warn '-All 与 -Components 同时给出，按全部组件处理。'
}

if ($All) { $Components = @('all') }

$useMenu = $Menu -or ($Components.Count -eq 0)
if ($useMenu) {
    if (Test-InteractiveConsole) {
        try {
            $choice = Invoke-ComponentMenu -Preselect $Components
            $Components = $choice.Components
            $Configuration = $choice.Configuration
            $Clean = [switch]$choice.Clean
            $ProfileDir = if ($Configuration -eq 'Release') { 'release' } else { 'debug' }
        } catch {
            Write-Warn ('交互界面不可用（{0}），改用默认选择。' -f $_.Exception.Message)
            if ($Components.Count -eq 0) { $Components = @('all') }
        }
    } elseif ($Components.Count -eq 0) {
        Write-Warn '当前不是交互终端，默认编译全部组件。'
        $Components = @('all')
    }
}

$selected = Resolve-Components
if ($selected.Count -eq 0) { Fail '没有选中任何组件。' }

# 安装包依赖：pnb 与 antumbra 必须有产物，缺了就补进编译队列
if ($selected.Contains('installer')) {
    foreach ($dep in 'pnb', 'antumbra') {
        if (-not $selected.Contains($dep)) {
            $selected.Add($dep)
            Write-Warn ("安装包需要 {0}，已自动加入编译队列。" -f $dep)
        }
    }
}
# 固定按依赖顺序执行
$script:Selected = @($BuildOrder | Where-Object { $selected.Contains($_) })

# ---------------------------------------------------------------- 版本 / 环境

function Get-ProjectVersion {
    if ($Version) { return $Version }
    $line = Select-String -LiteralPath $MainCargo -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1
    if (-not $line) { Fail "读不到版本号：$MainCargo" }
    return $line.Matches[0].Groups[1].Value
}

$ProjectVersion = Get-ProjectVersion
if ($ProjectVersion -notmatch '^\d+\.\d+\.\d+') { Fail "版本号格式不对：$ProjectVersion（要 x.y.z）" }

if (-not (Test-Path -LiteralPath $BuildRoot)) { New-Item -ItemType Directory -Path $BuildRoot -Force | Out-Null }
foreach ($dir in $BinDir, $DistDir, $LogDir) {
    if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
}

$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$script:LogPath = Join-Path $LogDir ("build-{0}.log" -f $stamp)

$cargo = Get-Command cargo -ErrorAction SilentlyContinue
if (-not $cargo) { Fail 'PATH 里找不到 cargo。先安装 Rust 工具链，或打开 “Rust 环境” 终端再运行。' }

Write-Banner
Write-Detail ('版本    {0}' -f $ProjectVersion)
Write-Detail ('日志    {0}' -f $script:LogPath)

try { Start-Transcript -LiteralPath $script:LogPath -Force | Out-Null } catch { }

# ---------------------------------------------------------------- target 目录

function Ensure-Target([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { New-Item -ItemType Directory -Path $Path -Force | Out-Null }
}

function Clear-Target([string]$Path, [string]$Label) {
    if (-not (Test-Path -LiteralPath $Path)) { return }
    Write-Detail ("清空 {0}：{1}" -f $Label, $Path)
    # 用 rd 而不是 Remove-Item：target 里常有超长路径与只读文件
    cmd /c rd /s /q "$Path"
    if (Test-Path -LiteralPath $Path) { Fail "清不掉 $Path" }
}

# ---------------------------------------------------------------- cargo 调用

function Invoke-CargoBuild {
    param(
        [string]$Manifest,
        [string]$TargetDir,
        [string[]]$CargoArgs,
        [string]$Label
    )

    Ensure-Target $TargetDir
    $common = @('build', '--manifest-path', $Manifest, '--target-dir', $TargetDir)
    if ($Configuration -eq 'Release') { $common += '--release' }
    $all = $common + $CargoArgs

    Write-Detail ('cargo ' + ($all -join ' '))
    $started = Get-Date
    & cargo @all 2>&1 | ForEach-Object { Write-Host ('      {0}' -f $_) -ForegroundColor DarkGray }
    $code = $LASTEXITCODE
    if ($code -ne 0) { Fail ("{0} 编译失败（exit {1}）" -f $Label, $code) }
    return (Get-Date) - $started
}

function Assert-Output([string]$Path, [string]$Label) {
    if (-not (Test-Path -LiteralPath $Path)) { Fail ("{0} 没有产出：{1}" -f $Label, $Path) }
    return Get-Item -LiteralPath $Path
}

# ---------------------------------------------------------------- 各组件

function Get-RuntimeDll {
    # cargo 正常会把 cdylib 抬到 release\ 根下；但如果根下那份被删过、
    # 而依赖产物还在，cargo 会认为“已是最新”而不补抬。这里回退到 deps\。
    $rootDll = Join-Path $MainTarget "$ProfileDir\pnb_runtime.dll"
    if (Test-Path -LiteralPath $rootDll) { return Get-Item -LiteralPath $rootDll }
    $depDll = Join-Path $MainTarget "$ProfileDir\deps\pnb_runtime.dll"
    if (Test-Path -LiteralPath $depDll) { return Get-Item -LiteralPath $depDll }
    return $null
}

function Build-Pnb {
    $t = Invoke-CargoBuild -Manifest $MainCargo -TargetDir $MainTarget -CargoArgs @('--bin', 'pnb') -Label 'pnb'
    $exe = Assert-Output (Join-Path $MainTarget "$ProfileDir\pnb.exe") 'pnb'
    $dll = Get-RuntimeDll
    return @{ Time = $t; Files = @($exe, $dll) }
}

function Build-Antumbra {
    $t = Invoke-CargoBuild -Manifest $MainCargo -TargetDir $MainTarget -CargoArgs @('--bin', 'antumbra') -Label 'antumbra'
    $exe = Assert-Output (Join-Path $MainTarget "$ProfileDir\antumbra.exe") 'antumbra'
    $dll = Get-RuntimeDll
    return @{ Time = $t; Files = @($exe, $dll) }
}

function Build-Facula {
    $t = Invoke-CargoBuild -Manifest $FaculaCargo -TargetDir $FaculaTarget -CargoArgs @('--bin', 'facula') -Label 'facula'
    $exe = Assert-Output (Join-Path $FaculaTarget "$ProfileDir\facula.exe") 'facula'
    return @{ Time = $t; Files = @($exe) }
}

function Build-Krait {
    $t = Invoke-CargoBuild -Manifest $KraitCargo -TargetDir $KraitTarget -CargoArgs @('--bins') -Label 'krait'
    $kc = Assert-Output (Join-Path $KraitTarget "$ProfileDir\kc.exe") 'kc'
    $molt = Join-Path $KraitTarget "$ProfileDir\molt.exe"
    return @{ Time = $t; Files = @($kc, (Get-Item -LiteralPath $molt -ErrorAction SilentlyContinue)) }
}

# ---------------------------------------------------------------- 安装包 stage

function Copy-StageFile([string]$From, [string]$ToDir) {
    if (-not (Test-Path -LiteralPath $From)) { return $false }
    if (-not (Test-Path -LiteralPath $ToDir)) { New-Item -ItemType Directory -Path $ToDir -Force | Out-Null }
    Copy-Item -LiteralPath $From -Destination $ToDir -Force
    return $true
}

function New-PackageLayout {
    param([string]$Root, [string]$Label)
    Write-Step ('摆放{0}目录' -f $Label)

    if (Test-Path -LiteralPath $Root) {
        cmd /c rd /s /q "$Root" > $null 2>&1
        if (Test-Path -LiteralPath $Root) { Fail "清不掉旧目录：$Root" }
    }
    $layoutBin = Join-Path $Root 'bin'
    $layoutDocs = Join-Path $Root 'docs'
    New-Item -ItemType Directory -Path $layoutBin, $layoutDocs -Force | Out-Null

    # 可执行文件：有哪个装哪个，pnb / antumbra 必须有
    $binNames = @('pnb.exe', 'antumbra.exe', 'facula.exe', 'kc.exe', 'molt.exe', 'pnb_runtime.dll')
    foreach ($name in $binNames) {
        $src = Join-Path $BinDir $name
        if (Test-Path -LiteralPath $src) {
            Copy-Item -LiteralPath $src -Destination $layoutBin -Force
        } else {
            Write-Warn ("bin 里没有 {0}，{1}将不含它" -f $name, $Label)
        }
    }
    foreach ($required in 'pnb.exe', 'antumbra.exe') {
        if (-not (Test-Path -LiteralPath (Join-Path $layoutBin $required))) { Fail ("{0}缺少核心程序：{1}" -f $Label, $required) }
    }

    # 文档：只装面向读者的，内部台账与归档不进包
    $docWhitelist = @(
        'Penumbra-语言规范-v1.0.pdf',
        'Krait-语言规范-v0.1-预览.pdf',
        '教程.md',
        '语法参考.md',
        'BCL参考.md',
        '项目文件.md',
        '窗体设计器.md',
        'VERDICT-内存管理理论.md',
        'IDE-命令总线.md',
        '异步调度.md',
        '参考实现详解.md',
        '反射与元数据.md',
        'Krait-能力清单.md',
        'Krait-外部库.md'
    )
    $docSrc = Join-Path $SourceRoot 'docs'
    $docCount = 0
    foreach ($name in $docWhitelist) {
        if (Copy-StageFile (Join-Path $docSrc $name) $layoutDocs) { $docCount++ }
    }
    $refSrc = Join-Path $docSrc 'reference'
    if (Test-Path -LiteralPath $refSrc) {
        Copy-Item -LiteralPath $refSrc -Destination $layoutDocs -Recurse -Force
        $refStage = Join-Path $layoutDocs 'reference'
        foreach ($name in '规范对齐审计.md', '外部目录清理-2026-12-05.md', 'A3-A10-收官记录-2026-12-05.md', 'Krait-进度-2026-12-06.md') {
            $stale = Join-Path $refStage $name
            if (Test-Path -LiteralPath $stale) { Remove-Item -LiteralPath $stale -Force }
        }
    }
    # 教程 PDF 若已编译，一并装进去
    $tutorialPdf = Get-ChildItem -LiteralPath $DistDir -Filter 'Penumbra-Tutorial-*.pdf' -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if ($tutorialPdf) {
        Copy-Item -LiteralPath $tutorialPdf.FullName -Destination (Join-Path $layoutDocs '教程.pdf') -Force
        $docCount++
    }
    if ($docCount -eq 0) { Fail "docs 里一份可发行文档都没有：$docSrc" }

    # 根文件
    Copy-StageFile (Join-Path $SourceRoot 'README.md') $Root | Out-Null
    if (-not (Copy-StageFile (Join-Path $SourceRoot 'LICENSE.md') $Root)) {
        Copy-StageFile (Join-Path $SourceRoot 'LICENSE') $Root | Out-Null
    }
    Copy-StageFile (Join-Path $SourceRoot 'installer\scripts\post-install.ps1') $Root | Out-Null
    Copy-StageFile (Join-Path $SourceRoot 'installer\scripts\uninstall.ps1') $Root | Out-Null

    # 安装脚本里的版本号跟随实际版本，避免注册表里永远写 1.0.0
    $postInstall = Join-Path $Root 'post-install.ps1'
    if (Test-Path -LiteralPath $postInstall) {
        # .NET 的 File.WriteAllText 按进程工作目录解析相对路径，
        # 不认 PowerShell 的当前位置；这里先钉成绝对路径再写。
        $postInstall = (Resolve-Path -LiteralPath $postInstall).Path
        $text = Get-Content -LiteralPath $postInstall -Raw
        $text = $text -replace "\`$version = '1\.0\.0'", "`$version = '$ProjectVersion'"
        [System.IO.File]::WriteAllText($postInstall, $text, (New-Object System.Text.UTF8Encoding($true)))
    }

    # 示例：优先 dev\examples（如果以后恢复），否则用 samples
    $examplesSrc = Join-Path $SourceRoot 'dev\examples'
    if (-not (Test-Path -LiteralPath $examplesSrc)) { $examplesSrc = Join-Path $SourceRoot 'samples' }
    if (Test-Path -LiteralPath $examplesSrc) {
        Copy-Item -LiteralPath $examplesSrc -Destination (Join-Path $Root 'examples') -Recurse -Force
        Get-ChildItem -LiteralPath (Join-Path $Root 'examples') -Recurse -File -ErrorAction SilentlyContinue |
            Where-Object { $_.Extension -in '.exe', '.pnbo', '.pnbx', '.pnbg', '.dll', '.pdb' -or $_.DirectoryName -match '\\build$' } |
            Remove-Item -Force -ErrorAction SilentlyContinue
    } else {
        Write-Warn ("没有示例目录，{0}将不含示例" -f $Label)
    }

    $files = Get-ChildItem -LiteralPath $Root -Recurse -File
    $bytes = ($files | Measure-Object -Property Length -Sum).Sum
    Write-Ok ('{0} {1} 个文件，{2}' -f $Label, $files.Count, (Format-Size ([long]$bytes)))
}

function New-InstallerStage {
    New-PackageLayout -Root $StageDir -Label '安装包'
}

function Test-StudioLayout {
    param([string]$Root)

    Write-Step '自检 Studio（位置与运行连接）'
    # 后面要 Push-Location 进 Studio 跑自检，这里先把相对路径钉成绝对，
    # 否则 $pnb 会按切换后的目录再解析一次。
    $Root = (Resolve-Path -LiteralPath $Root).Path
    $layoutBin = Join-Path $Root 'bin'
    $required = @{
        'pnb.exe'          = 1MB
        'antumbra.exe'     = 1MB
        'facula.exe'       = 1MB
        'kc.exe'           = 512KB
        'molt.exe'         = 128KB
        'pnb_runtime.dll'  = 256KB
    }
    foreach ($name in $required.Keys) {
        $path = Join-Path $layoutBin $name
        if (-not (Test-Path -LiteralPath $path)) { Fail ("Studio 缺少组件：{0}" -f $path) }
        $len = (Get-Item -LiteralPath $path).Length
        if ($len -lt $required[$name]) { Fail ("{0} 大小异常（{1}），可能没编完" -f $name, (Format-Size $len)) }
    }
    Write-Ok ('组件齐全：{0}' -f (($required.Keys | Sort-Object) -join '、'))

    # pnb 与 antumbra 都要从同目录加载 pnb_runtime.dll，缺一个就会启动失败
    foreach ($exe in 'pnb.exe', 'antumbra.exe') {
        if (-not (Test-Path -LiteralPath (Join-Path $layoutBin 'pnb_runtime.dll'))) {
            Fail ("{0} 找不到同级的 pnb_runtime.dll" -f $exe)
        }
    }

    $pnb = Join-Path $layoutBin 'pnb.exe'
    $kc = Join-Path $layoutBin 'kc.exe'
    $probeDir = Join-Path $Root '.studio-selfcheck'
    Push-Location $Root
    try {
        & $pnb --help > $null 2>&1
        if ($LASTEXITCODE -ne 0) { Fail 'pnb.exe 起不来（可能是缺 VC 运行库或 pnb_runtime.dll）' }
        Write-Ok 'pnb.exe 启动正常'

        $kcOut = & $kc --version 2>&1
        if ($LASTEXITCODE -ne 0) { Fail ('kc.exe 起不来：{0}' -f ($kcOut -join ' ')) }
        Write-Ok ('kc.exe 启动正常：{0}' -f (($kcOut | Select-Object -First 1) -join ''))

        # 真跑一遍编译 + VM：能过说明编译器、字节码与运行库链路完整
        if (Test-Path -LiteralPath $probeDir) { cmd /c rd /s /q "$probeDir" > $null 2>&1 }
        New-Item -ItemType Directory -Path $probeDir -Force | Out-Null
        $probe = Join-Path $probeDir 'selfcheck.pnb'
        [System.IO.File]::WriteAllText($probe, "namespace selfcheck;`n`nfn Main() {`n}`n", (New-Object System.Text.UTF8Encoding($false)))
        $runOut = & $pnb run $probe 2>&1
        $runCode = $LASTEXITCODE
        if ($runCode -ne 0) { Fail ('自检程序编译/运行失败：{0}' -f (($runOut | Select-Object -First 3) -join ' ')) }
        Write-Ok '自检程序编译并运行通过（VM + 运行库链路正常）'
    } finally {
        Pop-Location
        if (Test-Path -LiteralPath $probeDir) { cmd /c rd /s /q "$probeDir" > $null 2>&1 }
    }
}

function Remove-BuildIntermediates {
    param([switch]$KeepStage)
    Write-Step '清理编译中间目录'
    $targets = New-Object System.Collections.Generic.List[string]
    foreach ($path in @(
        $MainTarget,
        (Split-Path -Parent $KraitTarget),
        (Split-Path -Parent $FaculaTarget),
        (Split-Path -Parent $InstallerTarget),
        $StageDir,
        $BinDir
    )) {
        if ($KeepStage -and $path -eq $StageDir) { continue }
        if ($path -and -not $targets.Contains($path)) { $targets.Add($path) }
    }
    foreach ($path in $targets) {
        if (-not (Test-Path -LiteralPath $path)) { continue }
        $before = (Get-ChildItem -LiteralPath $path -Recurse -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
        cmd /c rd /s /q "$path" > $null 2>&1
        if (Test-Path -LiteralPath $path) { Write-Warn ('删不掉，已跳过：{0}' -f $path) }
        else { Write-Detail ('已删 {0}（{1}）' -f $path, (Format-Size ([long]$before))) }
    }
}

function Build-Installer {
    $t = Invoke-CargoBuild -Manifest $InstallerCargo -TargetDir $InstallerTarget -CargoArgs @() -Label 'installer'
    $stub = Assert-Output (Join-Path $InstallerTarget "$ProfileDir\nocturne-setup.exe") 'installer stub'
    # setup.exe 带 requireAdministrator 清单，未提权拉它会直接 740；打包用无清单的控制台小程序
    $packer = Assert-Output (Join-Path $InstallerTarget "$ProfileDir\nocturne-pack.exe") 'installer packer'

    New-InstallerStage

    Write-Step '打包单文件安装包'
    $out = Join-Path $DistDir ("NocturneStudio-{0}-Setup.exe" -f $ProjectVersion)
    if (Test-Path -LiteralPath $out) { Remove-Item -LiteralPath $out -Force }
    & $packer.FullName --stub $stub.FullName --src $StageDir --out $out 2>&1 | ForEach-Object { Write-Host ('      {0}' -f $_) -ForegroundColor DarkGray }
    if ($LASTEXITCODE -ne 0) { Fail ("打包失败（exit {0}）" -f $LASTEXITCODE) }
    $setup = Assert-Output $out '安装包'
    Write-Ok ('{0}  {1}' -f $setup.Name, (Format-Size $setup.Length))

    if (-not $KeepStage) {
        cmd /c rd /s /q "$StageDir" > $null 2>&1
        Write-Detail 'stage 已清理（-KeepStage 可保留）'
    }

    return @{ Time = $t; Files = @($setup); NoBin = $true }
}

# ---------------------------------------------------------------- 主流程

$script:StepTotal = $script:Selected.Count
if ($script:Selected -contains 'installer') { $script:StepTotal += 2 }   # stage + 打包
$isFullBuild = ($script:Selected.Count -eq $BuildOrder.Count)
$makeStudio = ($isFullBuild -and $Configuration -eq 'Release')
if ($makeStudio) { $script:StepTotal += 3 }   # Studio 布局 + 自检 + 清理
elseif (-not $isFullBuild) {
    Write-Warn '单编仅供调试：只更新 构建\bin，不整理 Studio、不清中间目录。'
    Write-Warn '正式产物请运行 .\build.ps1 -All（全编 → 安装包 → Studio → 自检 → 清中间目录）。'
}

foreach ($component in $script:Selected) {
    $title = $ComponentTable[$component].Title
    Write-Step ("编译 {0}（{1}）" -f $title, $component)

    if ($Clean) {
        switch ($component) {
            'pnb'      { Clear-Target $MainTarget '构建\target' }
            'antumbra' { Clear-Target $MainTarget '构建\target' }
            'facula'   { Clear-Target $FaculaTarget '构建\facula\target' }
            'krait'    { Clear-Target $KraitTarget '构建\krait\target' }
            'installer' { Clear-Target $InstallerTarget '构建\installer\target' }
        }
    }

    $result = switch ($component) {
        'pnb'      { Build-Pnb }
        'antumbra' { Build-Antumbra }
        'facula'   { Build-Facula }
        'krait'    { Build-Krait }
        'installer' { Build-Installer }
    }

    # 复制到统一的 bin（安装包从 bin 取件）；安装包本身不属于 bin
    $copied = New-Object System.Collections.ArrayList
    foreach ($file in $result.Files) {
        if ($null -eq $file) { continue }
        if (-not $result.ContainsKey('NoBin') -or -not $result.NoBin) {
            Copy-Item -LiteralPath $file.FullName -Destination $BinDir -Force
        }
        [void]$copied.Add($file)
    }

    $desc = ($copied | ForEach-Object { $_.Name }) -join '、'
    $size = ($copied | Measure-Object -Property Length -Sum).Sum
    Write-Ok ('{0}  {1}  {2}' -f $desc, (Format-Size ([long]$size)), (Format-Duration $result.Time))

    [void]$script:Results.Add([pscustomobject]@{
        Component = $component
        Title     = $title
        Files     = $desc
        Size      = Format-Size ([long]$size)
        Time      = Format-Duration $result.Time
    })
}

# ---------------------------------------------------------------- 标准交付：Studio + 清理

if ($makeStudio) {
    New-PackageLayout -Root $StudioDir -Label 'Studio'
    Test-StudioLayout -Root $StudioDir
    Remove-BuildIntermediates -KeepStage:$KeepStage
} elseif ($isFullBuild) {
    Write-Warn 'Debug 全编不整理 Studio（Studio 只从 Release 产物生成）。'
}

# ---------------------------------------------------------------- 汇总

$elapsed = (Get-Date) - $script:StartTime
Write-Host ''
Write-Host '  ── 构建完成 ──' -ForegroundColor Green
Write-Host ''
$script:Results | Format-Table -AutoSize -Property Title, Files, Size, Time | Out-String | Write-Host
Write-Host ('  总耗时 {0}' -f (Format-Duration $elapsed)) -ForegroundColor DarkGray
if ($makeStudio) {
    Write-Host ('  Studio   {0}（已自检，可直接运行或整目录拷走）' -f $StudioDir) -ForegroundColor Green
} else {
    Write-Host ('  产物目录 {0}' -f $BinDir) -ForegroundColor DarkGray
}
if ($script:Selected -contains 'installer') {
    Write-Host ('  安装包   {0}' -f (Join-Path $DistDir ("NocturneStudio-{0}-Setup.exe" -f $ProjectVersion))) -ForegroundColor DarkGray
}
Write-Host ('  日志     {0}' -f $script:LogPath) -ForegroundColor DarkGray
Write-Host ''

try { Stop-Transcript | Out-Null } catch { }

exit 0
