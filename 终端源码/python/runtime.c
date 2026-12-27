#include "py/compile.h"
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

int aura_python_exec(const char *name, const char *source, size_t length,
                     void *heap, size_t heap_size) {
    mp_stack_ctrl_init();
    mp_stack_set_limit(128 * 1024);
    gc_init(heap, (char *)heap + heap_size);
    mp_init();
    int status = 0;
    nlr_buf_t handler;
    if (nlr_push(&handler) == 0) {
        qstr file = qstr_from_str(name);
        mp_lexer_t *lexer = mp_lexer_new_from_str_len(file, source, length, 0);
        mp_parse_tree_t tree = mp_parse(lexer, MP_PARSE_FILE_INPUT);
        mp_call_function_0(mp_compile(&tree, file, false));
        nlr_pop();
    } else {
        mp_obj_print_exception(&mp_plat_print, MP_OBJ_FROM_PTR(handler.ret_val));
        status = 1;
    }
    mp_deinit();
    return status;
}
