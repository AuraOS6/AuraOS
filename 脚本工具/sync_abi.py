#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""sync_abi.py — 把权威 ABI 头同步到用户态副本，并在同步后校验一致性。

背景：ABI 号表必须单一权威定义源，但内核与应用是两套独立构建（不同 CFLAGS、
不同基址、没有共享 include 路径），因此采用"权威文件 + 生成副本"的方式，
由本脚本保证副本不漂移。

用法:
    python3 脚本工具/sync_abi.py          # 同步（权威 -> 用户态副本）
    python3 脚本工具/sync_abi.py --check  # 只校验，不写入（不一致则退出码 1）
"""
import sys, os, hashlib, re

# ============================================================================
# 仓库根定位：向上搜索同时包含 内核源码/ 与 用户源码/ 的目录，而不是依赖
# 脚本自身所在的层数。这样脚本移动位置时不会因为相对路径变化而失效。
# ============================================================================
HERE = os.path.dirname(os.path.abspath(__file__))


def _find_repo_root(start: str) -> str:
    cur = start
    for _ in range(8):                       # 最多上溯 8 层，防失控
        if (os.path.isdir(os.path.join(cur, '内核源码')) and
                os.path.isdir(os.path.join(cur, '用户源码'))):
            return cur
        parent = os.path.dirname(cur)
        if parent == cur:
            break
        cur = parent
    return ''


REPO = _find_repo_root(HERE)
if not REPO:
    sys.stderr.write(
        "FAIL: 找不到仓库根（从 %s 向上搜索，未找到同时含 内核源码/ 与 用户源码/ 的目录）\n"
        % HERE)
    sys.exit(1)

KERNEL_SRC = os.path.join(REPO, '内核源码')

AUTH = os.path.join(KERNEL_SRC, 'Aura内核', 'Aura头文件', 'AuraABI.h')

# 用户目录名由下面的候选列表探测并给出明确报错：目录改名时不应让 abi-check
# 因路径不存在而失败却难以定位原因。
USER = None
for _cand in ('用户源码',):
    _p = os.path.join(REPO, _cand, 'libc', 'AuraABI.h')
    if os.path.isdir(os.path.join(REPO, _cand)):
        USER = _p
        break
if USER is None:
    sys.stderr.write(
        "FAIL: 在仓库根下找不到用户源码目录（仓库根: %s）\n"
        "      期望结构: <用户源码>/libc/AuraABI.h\n" % REPO)
    sys.exit(1)

BANNER = """/* ============================================================================
 * AuraABI.h — 本文件是【生成副本】，请勿手改！
 * ----------------------------------------------------------------------------
 * 权威定义源：内核源码/AuraABI.h
 * 同步方式  ：python3 脚本工具/sync_abi.py
 * 校验方式  ：python3 脚本工具/sync_abi.py --check
 *
 * 【为什么要有副本而不是直接 include】
 *   内核源码/ 与用户源码/ 是两套独立构建（不同 CFLAGS、不同链接基址、
 *   历史上没有共享 include 路径）。引入共享路径要改两个 Makefile 的搜索
 *   路径，风险大于收益，故采用"权威文件 + 生成副本"。
 *   为防漂移，副本带权威文件的【内容指纹】，构建期会被校验。
 * ==========================================================================*/
"""


def fingerprint(text: str) -> str:
    """去掉注释与空行后的内容指纹：这样只改注释不会误报漂移，
       而改动任何号/名字都会立刻被检出。"""
    body = re.sub(r'/\*.*?\*/', '', text, flags=re.S)   # 去块注释
    body = re.sub(r'//[^\n]*', '', body)                # 去行注释
    lines = [l.strip() for l in body.splitlines() if l.strip()]
    return hashlib.sha256('\n'.join(lines).encode('utf-8')).hexdigest()[:16]


def main() -> int:
    if not os.path.exists(AUTH):
        print("找不到权威定义源: %s" % AUTH)
        return 1
    auth_text = open(AUTH, encoding='utf-8').read()
    fp = fingerprint(auth_text)

    # 生成副本：权威内容 + 头部横幅 + 指纹注释
    out = BANNER
    out += "/* 权威内容指纹: %s */\n" % fp
    out += auth_text
    # 用副本自己的宏名避免与权威冲突是不可能的（本来就要同名），故直接同内容。

    check_only = ('--check' in sys.argv)

    old = None
    if os.path.exists(USER):
        old = open(USER, encoding='utf-8').read()

    if check_only:
        # ====================================================================
        # 【2026-10-03 修正一个真实弱点】
        # 原实现只从副本里读出它【自己声明】的指纹，再与权威指纹比对。
        # 这意味着：手改副本里的号值、同时把"权威内容指纹"那一行也改成
        # 权威文件当前的指纹 —— 检查就会通过。
        # 那等于"两个文件 + 一句自证"，与本项目要消除的"同一契约多处定义
        # 且无编译期绑定"是同一类问题。
        #
        # 正确做法：校验【被校验对象的内容】，而不是对象里的自我声明。
        # 这里重新生成"应有的副本全文"，与磁盘上的副本做全量比较。
        # 指纹只作为给人看的诊断信息。
        # ====================================================================
        if old is None:
            print("FAIL: 用户态副本不存在: %s" % USER)
            print("  修复: python3 脚本工具/sync_abi.py")
            return 1
        expected = BANNER + ("/* 权威内容指纹: %s */\n" % fp) + auth_text
        if old != expected:
            print("FAIL: ABI 副本与权威定义源不一致（内容全量比对失败）")
            print("  权威指纹: %s" % fp)
            m = re.search(r'权威内容指纹:\s*([0-9a-f]+)', old)
            print("  副本自报指纹: %s" % (m.group(1) if m else "(缺失)"))
            # 指出第一处差异，便于定位
            for i, (a, b) in enumerate(zip(old.splitlines(), expected.splitlines())):
                if a != b:
                    print("  首个差异在第 %d 行:" % (i + 1))
                    print("    副本: %s" % a[:100])
                    print("    应为: %s" % b[:100])
                    break
            else:
                print("  （差异在行数/末尾，副本 %d 行，应为 %d 行）"
                      % (len(old.splitlines()), len(expected.splitlines())))
            print("  修复: python3 脚本工具/sync_abi.py")
            return 1
        print("OK: ABI 副本与权威定义源逐字节一致（指纹 %s）" % fp)
        return 0

    if old != out:
        os.makedirs(os.path.dirname(USER), exist_ok=True)
        open(USER, 'w', encoding='utf-8', newline='\n').write(out)
        print("已同步: %s" % USER)
        print("  权威指纹: %s" % fp)
    else:
        print("已是最新: %s" % USER)
    return 0


if __name__ == '__main__':
    sys.exit(main())
