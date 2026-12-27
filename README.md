# AuraOS

**AuraOS** 是一个面向 x86-64 的自研操作系统：以 GRUB2 引导，从单体内核、驱动框架到文本终端和 Rust 图形桌面，构成一条完整的实现链路。项目以**调度精细、总线贯通、中文友好**为方向，基于 GPL-2.0 开源。

> 当前为早期开发版本，主要在 VirtualBox 虚拟机中验证运行。

## 界面预览

![AuraOS 桌面 2.0](界面截图/桌面3.png)

*图形桌面 2.0：桌面图标、应用搜索、通知中心、底部停靠栏与系统托盘。*

![AuraOS 文本终端](界面截图/aura终端tty.png)

*文本终端：内核启动日志、shell 提示符，以及右侧的性能预览、常用命令与文件预览面板。*

![AuraOS 主题命令行](界面截图/主题命令行.jpg)

*主题命令行：切换到星空主题背景后的终端界面。*

## 特性亮点

- **全栈自研**：内核、驱动框架、用户态运行库、`.aua` 应用包、终端与图形桌面均由本仓库实现，从源码一路构建到可启动 ISO（引导使用 GRUB2）。
- **Aura 调度引擎**：每核独立的调度状态，公平 / 软实时 / 硬实时三类策略并存；支持虚拟时间公平、组配额预算、片长请求、硬实时准入、无滴答唤醒与自检。
- **模块总线**：模块以「模块号 + 方法号」统一登记和调用，支持同步调用、异步投递、方法级能力位与调用计数；模块还可以作为调度实体注册任务和周期工作。
- **内存管理**：E820 内存探测、伙伴系统、内核堆、页表管理、VMA 与 `mmap/munmap/mprotect`、用户态动态地址空间。
- **可插拔存储与驱动**：块设备层统一读写接口，支持 ATA PIO / AHCI / NVMe / virtio-blk / USB-MSC 等后端；VFS 搭配 FAT16/FAT32 持久化。
- **Rust 图形桌面 2.0**：`no_std` 的图形引擎、运行时与桌面主程序，配套任务管理器、设置、文件管理器等应用。
- **中文文本终端**：内置 220 条命令、17 个类别，覆盖文件、文本处理、压缩归档、进程、磁盘、网络、包管理、系统配置等日常操作。
- **内核网络栈**：以太网 / ARP / IPv4 / ICMP / UDP / TCP / Socket 直接内建于内核，搭配 e1000e 与 virtio-net 网卡驱动。

## 文档

完整文档见[项目文档总索引](项目文档/index.md)。文档按读者组织：

- **入门**：[构建与运行](项目文档/入门指南/构建与运行.md)、[测试](项目文档/入门指南/测试.md)
- **内核**：[概述](项目文档/内核文档/概述.md)、[启动流程](项目文档/内核文档/启动流程.md)、[Aura 调度引擎](项目文档/内核文档/调度器.md)、[模块总线](项目文档/内核文档/模块总线.md)、[内存管理](项目文档/内核文档/内存管理.md)、[存储与文件系统](项目文档/内核文档/存储与文件系统.md)、[中断与驱动](项目文档/内核文档/中断与驱动.md)、[进程与 IPC](项目文档/内核文档/进程与IPC.md)、[网络协议栈](项目文档/内核文档/网络协议栈.md)、[用户态与应用程序](项目文档/内核文档/用户态与应用程序.md)
- **开发**：[编码风格](项目文档/开发指南/编码风格.md)、[提交补丁](项目文档/开发指南/提交补丁.md)、[代码审查指南](项目文档/开发指南/代码审查指南.md)

## 快速开始

在 Linux 或 WSL 中，于仓库根目录执行。依赖与各构建目标的详细说明见 [构建与运行](项目文档/入门指南/构建与运行.md)。

```bash
sudo apt-get update
sudo apt-get install -y build-essential python3 xorriso mtools \
    grub-pc-bin grub-efi-amd64-bin grub-common
rustup toolchain install nightly --component rust-src

make            # 用户态应用 → 终端 → Rust 桌面 → 内核 → ISO
```

文本终端内置 [MicroPython 1.25.0](https://github.com/micropython/micropython/tree/v1.25.0)。首次构建终端会下载并校验源码，离线构建可将环境变量 `AURA_MICROPYTHON_ARCHIVE` 指向 [源码压缩包](https://codeload.github.com/micropython/micropython/tar.gz/refs/tags/v1.25.0) 的绝对路径。运行 `make test-python` 可在 x86-64 Linux 上验证解释器。

在 Aura 终端运行 `python -c 'print(7 / 2)'` 或 `python3 /hello.py`。直接输入 `python` 或 `python3` 进入交互模式。支持双精度浮点、`math` 模块、Unicode 和大整数。

```pycon
>>> import math
>>> x = 2.25
>>> math.sqrt(x)
1.5
>>> def twice(v):
...     return v * 2
...
>>> twice(x)
4.5
>>> exit()
```

多行语句用空行结束。Ctrl+C 取消当前输入，Ctrl+D、`exit()` 或 `quit()` 返回终端。每次执行或交互会话使用独立的 512 KiB GC 堆，脚本文件上限 128 KiB，交互输入缓冲区为 8 KiB。未启用外部模块导入或 pip。

生成的镜像位于 `编译产物/AuraOS.iso`，中间编译产物也统一放在 `编译产物/`。根 `make` 产出的 ISO 是精简桌面集，包含文本终端、Rust 桌面及五个内置应用（任务管理器、设置、文件管理器、计算器、记事本）；`make clean` 会清理中间产物但保留最终 ISO。使用 VirtualBox 启动（需要已有名为 `AuraOS` 的虚拟机）：

**直接下载最新镜像：** [AuraOS.iso（约 67 MB）](https://github.com/AuraOS6/AuraOS/raw/refs/heads/main/%E7%BC%96%E8%AF%91%E4%BA%A7%E7%89%A9/AuraOS.iso)

```powershell
powershell -ExecutionPolicy Bypass -File 脚本工具\run_vm.ps1 -VmName "AuraOS" -Headless
```

更多打包选项、串口日志位置与 VirtualBox 虚拟机故障排查见 [构建与运行](项目文档/入门指南/构建与运行.md)。

## 项目结构

```text
AuraOS/
├─ 项目文档/              面向开源读者的文档（入口：项目文档/index.md）
├─ 内核源码/
│  ├─ Aura内核/              内核核心源码（调度、模块总线、内存、VFS、IPC、网络等）
│  │  └─ Aura头文件/         内核与用户态共享的契约头
│  ├─ 驱动文件(x86-64)/      显示、键鼠、USB、存储、网卡、ACPI、RTC 等驱动
│  ├─ 字库源/                字体数据
│  └─ Makefile、build_iso.sh、linker.ld
├─ 用户源码/
│  ├─ libc/、crt0.c、link_user.ld、pack_aura.sh
│  ├─ Aura桌面2.0/           Rust 桌面 workspace（含独立共享引擎服务 crate）
│  ├─ 服务/（含本地 deb 安装器 debin.c）、媒体/、工具/、测试/、icons/、图标资源/、rootfs/
│  └─ Makefile、build_aura2.sh、build_engine.sh、build_zm.sh
├─ 终端源码/               终端模块、服务宿主与打包脚本
├─ 可选源码/                  可选桌面原型（Material桌面，make material-iso 单独构建）
├─ 脚本工具/                  构建、校验、虚拟机启动与资源生成脚本
├─ 测试用例/                  调度器用户态测试
├─ 界面截图/                  终端与桌面截图
├─ 编译产物/                  中间构建产物与最终 ISO（AuraOS.iso）
├─ Makefile
├─ LICENSE（GPL-2.0）
└─ .github/workflows/build.yml
```

## 项目状态

AuraOS 仍处于早期开发阶段，接口与行为会持续演进。当前版本的已知情况：

- **所有 `.aua` 应用统一在 CPL3（ring3）运行**：加载器为每个应用建立独立页表并通过 `iretq` 进入 CPL3，不再按路径过滤或把并发应用降级到 ring0；每个任务拥有独立的内核入口栈、用户返回现场和蹦床表，调度切换时恢复对应的 CR3 与现场。`ring3=1`、`ring3path=` 仅作为兼容参数保留。CPL3 权限模型与内核入口仍在持续加固，暂不应将其视为完整的安全隔离边界。
- **用户态服务回复路径未接通**：用户态服务宿主的自动启动暂时关闭，`0x0600` 的跨域调用目前使用内核内注册的处理函数来演示。
- **AHCI 只读**：块设备层的 AHCI 后端目前只登记了读路径，暂不支持经 AHCI 写盘；NVMe 与 virtio-blk 支持读写。
- **VFS 持久化仅支持显式回写**：普通 VFS 写入只修改内存 inode；只有通过 `sys_mount_fat` 投影的普通文件，在调用 `fsync` 时才会把当前内容写回 FAT。其他 VFS inode 的 `fsync` 返回 `EOPNOTSUPP`，`close` 也不保证落盘。
- **自动化测试覆盖有限**：目前只有调度器的阻塞/唤醒与定时睡眠两个用户态探针接入 `make test`，尚无自动化的文件系统、网络和虚拟机启动测试。
- **默认镜像**：包含终端、Rust 桌面，以及可直接打开的 Aura 任务管理器、设置、文件管理器、计算器和记事本；debin、软件包服务等开发与服务工具仍可按需单独构建。

## 参与贡献

欢迎提交 Issue 与 PR。开始之前请阅读[编码风格](项目文档/开发指南/编码风格.md)、[提交补丁](项目文档/开发指南/提交补丁.md)和[代码审查指南](项目文档/开发指南/代码审查指南.md)。提交前至少确认：

1. `make kernel` 能通过；
2. `make test` 的两个调度器探针均通过；
3. 中间构建产物只位于 `编译产物/`，源码目录未遗留临时文件；最终 ISO 可保留。

## 许可证

本项目以 **GNU General Public License v2.0** 发布，全文见 [LICENSE](LICENSE)。

仓库内包含第三方来源的素材与二进制：`内核源码/字库源/GNU_Unifont字库_18.0.01.hdf` 由 GNU Unifont 18.0.01 转换而来（GPLv2+ 字体嵌入例外）；`用户源码/rootfs/` 下有预置的 `libc.so.6`、`ld-linux-x86-64.so.2` 等二进制。再分发时请一并核对它们的原始许可证。
