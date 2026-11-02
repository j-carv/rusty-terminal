/* C ABI of rusty-luau.dll (the Luau engine shim). The Rust side binds exactly this, by hand,
 * with LoadLibraryW/GetProcAddress (src/platform/mods/ffi.rs). Bump RL_ABI_VERSION on any change.
 *
 * Values cross the boundary as one compact binary encoding (see core::mods::value in Rust):
 *   0 nil | 1 false | 2 true | 3 number (f64 LE) | 4 string (u32 len + bytes)
 *   5 list (u32 count + values) | 6 map (u32 count + (string key, value)*) | 7 function (u32 handle)
 * Argument lists are encoded as one list value. Functions become integer handles that the host
 * later passes to rl_call; rl_release frees one. Everything is single-threaded: one VM is only
 * ever used by one thread at a time, and a host function must not call back into the same VM.
 */
#ifndef RUSTY_LUAU_H
#define RUSTY_LUAU_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define RL_ABI_VERSION 1

/* Status codes returned by rl_run / rl_call / rl_register / rl_seal. */
enum {
    RL_OK = 0,
    RL_ERR_RUNTIME = 1,  /* the script raised an error; message in rl_last_error */
    RL_ERR_COMPILE = 2,  /* syntax error; message in rl_last_error */
    RL_ERR_BUDGET = 3,   /* the call exceeded its time budget and was aborted */
    RL_ERR_MEMORY = 4,   /* the VM hit its memory cap */
    RL_ERR_USAGE = 5,    /* wrong call order, unknown handle, bad arguments */
    RL_ERR_INTERNAL = 6  /* a C++ exception escaped; should not happen */
};

/* Host id reserved for `require`: the shim asks the host for the source of module `name`. The
 * args are a list with one string; the host answers with a string (source), or fails with a
 * message. */
#define RL_HOST_REQUIRE 0xFFFFFFF0u

/* Host function. Returns 0 and a result value in (*out, *out_len) (out_len 0 means nil), or
 * nonzero and an error message (a string value's bytes, no tag) in (*out, *out_len). The buffer
 * belongs to the host and must stay valid until the next host call or until rl_call/rl_run
 * returns. */
typedef int (*rl_host_fn)(void* user, uint32_t id, const uint8_t* args, size_t args_len,
                          const uint8_t** out, size_t* out_len);

typedef struct rl_config {
    size_t memory_limit; /* bytes the VM may hold, including the standard libraries (0 = 8 MiB) */
    rl_host_fn host;
    void* user;
} rl_config;

typedef struct rl_vm rl_vm;

uint32_t rl_abi_version(void);
/* Version string of the embedded Luau, e.g. "0.745". */
const char* rl_luau_version(void);

rl_vm* rl_create(const rl_config* config);
void rl_destroy(rl_vm* vm);

/* Registers a host function at a dotted global path (for example "rusty.status.set"), creating
 * the intermediate tables. Only valid before rl_seal. */
int rl_register(rl_vm* vm, const char* path, uint32_t id);

/* Runs the embedded prelude (print, warn, require, util helpers), then locks the standard
 * libraries and the registered API read-only and creates the mod's sandboxed environment. After
 * this, rl_run and rl_call are allowed and rl_register is not. */
int rl_seal(rl_vm* vm);

/* Compiles and runs a chunk in the mod's environment (the main file, once). budget_ms bounds the
 * run (0 = unlimited, for tests only). */
int rl_run(rl_vm* vm, const char* chunkname, const char* src, size_t len, uint32_t budget_ms);

/* Calls the function behind `handle` with an encoded argument list. On RL_OK the first result,
 * encoded, is in (*out, *out_len) (valid until the next call into this VM; length 0 = nil). */
int rl_call(rl_vm* vm, uint32_t handle, const uint8_t* args, size_t args_len, uint32_t budget_ms,
            const uint8_t** out, size_t* out_len);

void rl_release(rl_vm* vm, uint32_t handle);

/* Message of the last failed call (valid until the next call; empty when none). */
const char* rl_last_error(rl_vm* vm);
/* Bytes currently held by the VM (what the memory cap is checked against). */
size_t rl_memory_used(rl_vm* vm);
/* Collects garbage now (used when a mod is idle, to hand memory back). */
void rl_collect(rl_vm* vm);

#ifdef __cplusplus
}
#endif

#endif
