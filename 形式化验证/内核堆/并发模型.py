#!/usr/bin/env python3
"""slab 空闲链在双核并发/抢占交错下的有限状态模型。

锁与对象的修改是原子观察点：线程必须先拿锁，在持锁时执行一个分配/释放或
拒绝路径，然后释放锁。释放时只允许归还自己拥有的块；错线程释放/野指针属于
调用者违反内存安全契约，不在内核分配器可恢复范围内。
"""
from collections import deque
from dataclasses import dataclass

FREE, ALLOC = 0, 1
N, UNSET = 4, -1


@dataclass(frozen=True)
class S:
    status: tuple       # FREE/ALLOC
    nxt: tuple
    head: int
    owner: tuple        # UNSET for free, thread id for allocated
    holder: int         # UNSET when unlocked


def init():
    return S((FREE,) * N, tuple(i - 1 for i in range(N)), N - 1, (UNSET,) * N, UNSET)


def check(s):
    seen, p = set(), s.head
    while p != UNSET:
        assert p not in seen, "空闲链有环/重复"
        assert s.status[p] == FREE and s.owner[p] == UNSET
        seen.add(p)
        p = s.nxt[p]
    assert seen == {i for i in range(N) if s.status[i] == FREE}, "链集合≠空闲集合"
    for i in range(N):
        if s.status[i] == ALLOC:
            assert s.owner[i] in (0, 1)
        else:
            assert s.owner[i] == UNSET
    # 一个块只有一个owner字段，取值为单个线程或空，故不存在双所有者。
    assert s.holder in (UNSET, 0, 1)


def lock(s, t):
    assert s.holder == UNSET
    return S(s.status, s.nxt, s.head, s.owner, t)


def unlock(s):
    return S(s.status, s.nxt, s.head, s.owner, UNSET)


def alloc_locked(s):
    t = s.holder
    if s.head == UNSET:
        return s
    i = s.head
    st, own = list(s.status), list(s.owner)
    st[i], own[i] = ALLOC, t
    return S(tuple(st), s.nxt, s.nxt[i], tuple(own), t)


def free_owned_locked(s, i):
    t = s.holder
    # 合法归还：i属于当前线程；先由头校验确认不是double free。
    if not (0 <= i < N):
        return s
    if s.status[i] == FREE:             # double free：拒绝，不改链
        return s
    if s.owner[i] != t:                  # 非所有者释放违反调用者契约：不建模为合法转移
        return None
    st, own, nx = list(s.status), list(s.owner), list(s.nxt)
    st[i], own[i], nx[i] = FREE, UNSET, s.head
    return S(tuple(st), tuple(nx), i, tuple(own), t)


def main():
    start = init()
    check(start)
    q, seen = deque([start]), {start}
    edges = 0
    while q:
        s = q.popleft()
        outs = []
        if s.holder == UNSET:
            outs = [lock(s, 0), lock(s, 1)]
        else:
            # 持有锁后可以分配、释放自己拥有的任一块、double-free空闲块。
            a = alloc_locked(s)
            outs.append(unlock(a))
            for i in range(N):
                f = free_owned_locked(s, i)
                if f is not None:
                    outs.append(unlock(f))
            # 持锁但不改变状态的拒绝路径（分配失败、释放已释放块等）
            outs.append(unlock(s))
        for t in outs:
            check(t)
            edges += 1
            if t not in seen:
                seen.add(t)
                q.append(t)
    print(f"双线程、N={N}：可达状态={len(seen)}，转移={edges}")
    print("所有交错满足：锁互斥持有；任一已分配块仅属于一个线程；")
    print("空闲链无环/无重复且恰好是未被拥有的块；double-free不重复挂链；满页分配失败不变")


if __name__ == "__main__":
    main()
