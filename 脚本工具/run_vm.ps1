<#
AuraOS — VirtualBox 启动器

用法：
    powershell -ExecutionPolicy Bypass -File 脚本工具\run_vm.ps1
    powershell -ExecutionPolicy Bypass -File 脚本工具\run_vm.ps1 -VmName "AuraOS" -Headless
    powershell -ExecutionPolicy Bypass -File 脚本工具\run_vm.ps1 -Seconds 120

默认行为：关掉同名 VM → 把新 ISO 挂到光驱 → 启动 → 等串口出现 ring3 标记。

【为什么不自己造 VM】
    已有一台配置正确、实测能启动的 VM（内存/CPU/固件/存储控制器都是调好的）。
    自造一台会把内存、CPU 数、固件类型全换成猜测值，症状就不可比了 ——
    "换了个环境所以跑不起来"会让排查完全失去意义。

【2026-12-07 修正】
    · 存储控制器按 VM 实际配置探测（AHCI / IDE 都可能），不再写死 'IDE'
    · 串口日志路径与 VM 的 uart1 设置对齐：路径不一致时串口静默不输出，
      表现为"串口 0 字节"，很容易被误判成"内核没启动"
#>
param(
    [string]$VmName = 'AuraOS',
    [string]$Iso = '',
    [switch]$Headless,
    [int]$Seconds = 90,
    [string]$VBoxManage = ''
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'vm-common.ps1')

try {
    $vbox = Resolve-VBoxManage -Explicit $VBoxManage
    $root = Get-AuraRepoRoot -ScriptPath $MyInvocation.MyCommand.Path
    if (-not $Iso) { $Iso = Resolve-AuraIso -RepoRoot $root }
} catch {
    Write-Host ("ERROR: " + $_.Exception.Message) -ForegroundColor Red
    exit 1
}

# ---- 确认 VM 存在 ----
$vms = (& $vbox list vms) | Out-String
if ($vms -notmatch [regex]::Escape('"' + $VmName + '"')) {
    Write-Host ("找不到虚拟机: " + $VmName) -ForegroundColor Red
    Write-Host "可用虚拟机：" -ForegroundColor Yellow
    $vms -split "`n" | Where-Object { $_.Trim() } | ForEach-Object { Write-Host ("  " + $_) }
    exit 1
}

Write-Host ("ISO : " + $Iso) -ForegroundColor Cyan
Write-Host ("VM  : " + $VmName) -ForegroundColor Cyan

# ---- 关闭 VM（只在确实运行时关，否则 VBoxManage 会往 stderr 写错误，
#      在 $ErrorActionPreference='Stop' 下会变成致命异常）----
$running = (& $vbox list runningvms) | Out-String
if ($running -match [regex]::Escape('"' + $VmName + '"')) {
    Write-Host "关闭 VM ..." -ForegroundColor DarkGray
    & $vbox controlvm $VmName poweroff 2>$null | Out-Null
    Start-Sleep -Seconds 3
}

# ---- 读出控制器与串口配置 ----
$info = (& $vbox showvminfo $VmName --machinereadable) | Out-String
$ctlNames = @()
foreach ($m in [regex]::Matches($info, 'storagecontrollername\d+="([^"]+)"')) {
    $ctlNames += $m.Groups[1].Value
}
if ($ctlNames.Count -eq 0) {
    Write-Host "VM 没有存储控制器，无法挂载 ISO" -ForegroundColor Red; exit 1
}
# 优先 AHCI（SATA），否则用第一个
$ctl = if ($ctlNames -contains 'AHCI') { 'AHCI' } else { $ctlNames[0] }
Write-Host ("光驱控制器: " + $ctl + "  (VM 可用: " + ($ctlNames -join ', ') + ")") -ForegroundColor DarkGray

# ---- 串口日志路径必须与 VM 的 uart1 一致 ----
# VirtualBox 的串口文件后端（DrvHostSerial）打不开含中文的路径：
# 仓库位于中文目录时，把 uartmode1 指到 编译产物\vbox_serial.log 会让
# 虚拟机在开机前就以 VERR_INVALID_HANDLE 异常退出（VBox.log：Failed to open host device）。
# 因此日志固定放到纯 ASCII 的用户目录下，ISO 路径仍可包含中文。
$logDir = Join-Path $env:USERPROFILE '.aura-vbox'
if (-not (Test-Path $logDir)) {
    New-Item -ItemType Directory -Force -Path $logDir | Out-Null
}
$log = Join-Path $logDir 'vbox_serial.log'
# 语法是 `--uartmode1 file <path>`（两个参数）。旧脚本传单个 "file,<path>"
# 会把这个整串当成 DevicePath，VBox 启动时报 VERR_INVALID_HANDLE。
# 每次都重设一次：旧配置即使路径相同，也可能是错误的 DevicePath 形式。
Write-Host ("串口文件 -> " + $log) -ForegroundColor Yellow
& $vbox modifyvm $VmName --uart1 0x3F8 4 --uartmode1 file $log | Out-Null
if (Test-Path $log) { Remove-Item $log -Force -ErrorAction SilentlyContinue }

# ---- 挂载 ISO 并启动 ----
Write-Host "挂载 ISO ..." -ForegroundColor DarkGray
& $vbox storageattach $VmName --storagectl $ctl --port 0 --device 0 `
    --type dvddrive --medium $Iso | Out-Null

$type = if ($Headless) { 'headless' } else { 'gui' }
Write-Host ("启动 VM（" + $type + "）...") -ForegroundColor DarkGray
& $vbox startvm $VmName --type $type | Out-Null

Write-Host ("串口日志: " + $log) -ForegroundColor DarkGray
for ($i = 0; $i -lt $Seconds; $i += 2) {
    Start-Sleep -Seconds 2
    if (Test-Path $log) {
        $hit = Select-String -Path $log -Pattern '进入 CPL3' -Encoding UTF8 -ErrorAction SilentlyContinue
        if ($hit) { Write-Host "已进入 ring3（CPL3）" -ForegroundColor Green; break }
    }
}
if (Test-Path $log) {
    Write-Host ("串口日志大小: " + (Get-Item $log).Length + " 字节") -ForegroundColor DarkGray
} else {
    Write-Host "!! 串口日志未创建" -ForegroundColor Red
}
