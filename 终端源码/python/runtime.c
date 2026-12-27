#include <string.h>
#include "py/compile.h"
#include "py/repl.h"
#include "py/gc.h"
#include "py/runtime.h"
#include "py/stackctrl.h"
#include "shared/runtime/gchelper.h"

extern void aura_python_output(const char *s, size_t len);

void mp_hal_stdout_tx_strn_cooked(const char *s, size_t len) {
    aura_python_output(s, len);
}

void gc_collect(void) {
    gc_collect_start();
    gc_helper_collect_regs_and_stack();
    gc_collect_end();
}

void nlr_jump_fail(void *value) {
    (void)value;
    __builtin_trap();
}

// Freestanding 构建不会自动把 libc 调用替换成编译器内建函数。
// MicroPython 解析 float("nan") 时只请求默认的空 payload。
double nan(const char *tag) { (void)tag; return __builtin_nan(""); }
double fabs(double x) { return __builtin_fabs(x); }
double copysign(double x, double y) { return __builtin_copysign(x, y); }

extern int aura_python_read(char *line, int capacity);

static int execute(const char *name, const char *source, size_t length, bool repl) {
    int status = 0;
    nlr_buf_t handler;
    if (nlr_push(&handler) == 0) {
        qstr file = qstr_from_str(name);
        mp_lexer_t *lexer = mp_lexer_new_from_str_len(file, source, length, 0);
        mp_parse_tree_t tree = mp_parse(lexer, repl ? MP_PARSE_SINGLE_INPUT : MP_PARSE_FILE_INPUT);
        mp_call_function_0(mp_compile(&tree, file, repl));
        nlr_pop();
    } else {
        if (repl && mp_obj_is_type(MP_OBJ_FROM_PTR(handler.ret_val), &mp_type_SystemExit)) {
            return -1;
        }
        mp_obj_print_exception(&mp_plat_print, MP_OBJ_FROM_PTR(handler.ret_val));
        status = 1;
    }
    return status;
}

// 保持同一解释器上下文直到退出。每条语句单独捕获异常。
static int interact(void) {
    char source[8192];
    size_t used = 0;
    mp_print_str(&mp_plat_print, "MicroPython 1.25.0 (AuraOS)  exit() / Ctrl+D\n");
    for (;;) {
        mp_print_str(&mp_plat_print, used ? "... " : ">>> ");
        int n = aura_python_read(source + used, sizeof(source) - used);
        if (n < 0) {
            mp_print_str(&mp_plat_print, "\n");
            if (n == -1) return 0;
            used = 0;  // Ctrl+C 取消当前输入
            continue;
        }
        if (!used && !n) continue;
        used += n;
        if (!strcmp(source, "exit()") || !strcmp(source, "quit()")) return 0;
        if (mp_repl_continue_with_input(source)) {
            if (used + 2 >= sizeof(source)) {
                mp_print_str(&mp_plat_print, "Input too long\n");
                used = 0;
            } else {
                source[used++] = '\n';
            }
            continue;
        }
        if (execute("<stdin>", source, used, true) < 0) return 0;
        used = 0;
    }
}

int aura_python_exec(const char *name, const char *source, size_t length,
                     void *heap, size_t heap_size) {
    mp_stack_ctrl_init();
    mp_stack_set_limit(128 * 1024);
    gc_init(heap, (char *)heap + heap_size);
    mp_init();
    int status = source ? execute(name, source, length, false) : interact();
    mp_deinit();
    return status;
}
