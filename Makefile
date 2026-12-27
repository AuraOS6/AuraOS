# ============================================================================
# AuraOS 顶层构建入口
# ----------------------------------------------------------------------------
#   make            一键构建：应用 → 终端 → 桌面 → 内核 → ISO
#   make apps       只构建用户态应用（.aua）
#   make terminal   只构建终端
#   make desktop    只构建 Rust 桌面（需要 cargo）
#   make engine     只构建共享图形引擎 Aura图形引擎2.0（两套桌面共用的 crate）
#   make material-iso  生成含两套桌面的镜像（gui -1 / gui -2 选择），依赖见 可选源码/Material桌面/README.md
#   make builtin-apps  构建任务管理器/设置/文件管理器/计算器/记事本五个 Rust 应用
#   make kernel     只编译内核
#   make iso        只打包 ISO（前提：应用/内核已构建）
#   make test       调度器冒烟测试（用户态，不需要虚拟机）
#   make clean      清理中间构建产物（保留 编译产物/AuraOS.iso）
#   make distclean  清理整个 编译产物/（包括 ISO）
#   make help       显示本帮助
#
# 依赖：gcc / ld / make；ISO 另需 xorriso、mtools、grub-mkrescue。
# ============================================================================

.PHONY: all apps terminal desktop engine builtin-apps kernel iso test clean distclean help

all:
	@bash 脚本工具/build_all.sh

apps:
	$(MAKE) -C 用户源码

terminal:
	@bash 终端源码/build.sh

desktop:
	@bash 用户源码/build_aura2.sh

# 共享图形引擎独立构建：Aura桌面2.0 与 Material桌面 均依赖同一 crate。
engine:
	@cd 用户源码/Aura桌面2.0 && RUSTFLAGS="-C relocation-model=static -C code-model=large" \
		CARGO_TARGET_DIR="$(CURDIR)/编译产物/用户构建/Rust" \
		~/.cargo/bin/cargo +nightly build -Z build-std=core \
		--target x86_64-unknown-linux-gnu --release -p aura-graphics-engine-2

builtin-apps: apps
	@bash 用户源码/build_zm.sh

kernel:
	$(MAKE) -C 内核源码

iso:
	@MINI_GUI=1 MINI_GUI_EXTRA= $(MAKE) -C 内核源码 iso
	@ls -lh 编译产物/AuraOS.iso

.PHONY: material-iso
material-iso: desktop builtin-apps terminal kernel
	@python3 可选源码/Material桌面/准备.py
	@bash 用户源码/build_aura2.sh --material
	@MINI_GUI=1 MINI_GUI_EXTRA= AURA_MATERIAL=1 $(MAKE) -C 内核源码 iso
	@ls -lh 编译产物/AuraOS-Material.iso

test:
	@bash 测试用例/run_scheduler.sh

clean:
	# 中间产物全部在 编译产物/ 内。最终 ISO 保留，便于直接启动或分发。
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

distclean: clean
	@rm -rf 编译产物
	@echo "已清理整个 编译产物/（包括 ISO）"

help:
	@sed -n '2,18p' Makefile | sed 's/^# \{0,1\}//'
