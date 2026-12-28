# ============================================================================
# AuraOS 顶层构建入口
# ----------------------------------------------------------------------------
#   make            一键构建：应用 → 终端 → 桌面 → Material 桌面 → 内核 → ISO
#   make apps       只构建用户态应用（.aua）
#   make terminal   只构建终端
#   make desktop    只构建 Rust 桌面（需要 cargo）
#   make engine     只构建共享图形引擎 Aura图形引擎2.0（两套桌面共用的 crate）
#   make material-iso  单独准备 Material 桌面资源并出镜像（默认 make 只出 Aura桌面2.0 单桌面）
#   make builtin-apps  构建任务管理器/设置/文件管理器/计算器/记事本五个 Rust 应用
#   make kernel     只编译内核
#   make iso        只打包 ISO（前提：应用/内核已构建；有 Material 包时一并收录）
#   make test       调度器冒烟测试（用户态，不需要虚拟机）
#   make clean      清理中间构建产物（保留 编译产物/ 目录与 AuraOS.iso）
#   make help       显示本帮助
#
# 依赖：gcc / ld / make；ISO 另需 xorriso、mtools、grub-mkrescue。
# ============================================================================

.PHONY: all apps terminal desktop engine builtin-apps kernel iso test clean help

all:
	@bash 脚本工具/build_all.sh

apps:
	$(MAKE) -C 用户源码

terminal:
	@bash 终端源码/build.sh

.PHONY: test-python
test-python: terminal
	gcc -no-pie 终端源码/python/smoke.c 编译产物/用户构建/终端/python/python.o -o 编译产物/用户构建/终端/python/smoke
	编译产物/用户构建/终端/python/smoke

desktop:
	@bash 用户源码/build_aura2.sh

# 共享图形引擎独立构建：产出 run/Aura图形引擎2.0/Aura图形引擎2.0.aua，
# 两套桌面加载期绑定 aura_gfx_*，不再各自携带液态玻璃与光栅实现。
engine:
	@bash 用户源码/build_engine.sh

builtin-apps: apps
	@bash 用户源码/build_zm.sh

kernel:
	$(MAKE) -C 内核源码

iso:
	@if [ -f 编译产物/Material/Material桌面/Material桌面.aua ]; then \
	    MINI_GUI=1 MINI_GUI_EXTRA= AURA_MATERIAL=1 $(MAKE) -C 内核源码 iso; \
	 else \
	    MINI_GUI=1 MINI_GUI_EXTRA= $(MAKE) -C 内核源码 iso; \
	 fi
	@ls -lh 编译产物/AuraOS.iso

.PHONY: material-iso
material-iso: desktop builtin-apps terminal kernel
	@python3 可选源码/Material桌面/准备.py
	@bash 用户源码/build_aura2.sh --material
	@MINI_GUI=1 MINI_GUI_EXTRA= AURA_MATERIAL=1 $(MAKE) -C 内核源码 iso
	@ls -lh 编译产物/AuraOS.iso

test:
	@bash 测试用例/run_scheduler.sh

clean:
	# 中间产物全部在 编译产物/ 内。编译产物/ 目录本身与最终 ISO 一律保留，
	# 便于直接启动或分发；不提供连带删除 ISO 的清理目标。
	@mkdir -p 编译产物
	@rm -rf 编译产物/内核构建 编译产物/用户构建 编译产物/应用产物 \
	        编译产物/镜像暂存 编译产物/构建日志 编译产物/Material
	@rm -f 编译产物/compile_commands.json
	# 兼容清理旧版本遗留在源码目录的产物。
	@rm -rf 内核源码/AuraOS生成 内核源码/build 内核源码/iso run 内核源码/.cache
	@find 用户源码 终端源码 -type f \
	    \( -name '*.o' -o -name '*.d' -o -name '*.elf' -o -name '*.aua' \
	       -o -name '*.hdun' -o -name '*.map' \) -delete 2>/dev/null || true
	@rm -f compile_commands.json 内核源码/compile_commands.json
	@if [ -f 编译产物/AuraOS.iso ]; then \
	    echo "已清理中间构建产物，保留最终 ISO: 编译产物/AuraOS.iso"; \
	    ls -lh 编译产物/AuraOS.iso; \
	else \
	    echo "已清理中间构建产物（未找到最终 ISO）"; \
	fi

help:
	@sed -n '2,18p' Makefile | sed 's/^# \{0,1\}//'
