// C ABI shim (rusty_luau.h) over the vendored Luau 0.745 VM and compiler (vendor/luau).
// Built into rusty-luau.dll by scripts/build-luau.sh. rterm.exe loads the DLL only when a mod is
// enabled; nothing here is linked into rterm.exe itself.
//
// Rules of this file:
// - No C++ exception may cross the C boundary. Every exported function catches what it can.
// - Luau errors are C++ exceptions inside the VM (lua_exception, derived from std::exception). They
//   are caught only by lua_pcall/lua_cpcall, so every entry into Lua from here goes through
//   run_job (lua_cpcall). std::bad_alloc is converted to an error code or a Lua error; nothing else
//   is caught.
// - The time budget and the memory cap are enforced in the VM hooks (interrupt_cb, alloc_fn).

#include "rusty_luau.h"

#include "lua.h"
#include "lualib.h"
#include "luacode.h"

#include <chrono>
#include <cstdlib>
#include <cstring>
#include <new>
#include <string>
#include <vector>

namespace {

// Value tags of the encoding (see rusty_luau.h).
constexpr uint8_t kNil = 0, kFalse = 1, kTrue = 2, kNumber = 3, kString = 4, kList = 5, kMap = 6, kFunction = 7;

constexpr int kMaxDepth = 32;
constexpr size_t kDefaultMemory = size_t(8) << 20;
constexpr unsigned kClockEvery = 1024; // safepoints between two reads of the clock

const char* const kRegHandles = "rl_handles"; // registry: handle -> function
const char* const kRegIds = "rl_ids";         // registry: function -> handle
const char* const kRegModules = "rl_modules"; // registry: module name -> result
const char* const kRegLoading = "rl_loading"; // registry: module name -> true while it loads
const char* const kRegThread = "rl_thread";   // registry: the thread the mod runs on
const char* const kBudgetMsg = "execution time budget exceeded";
const char* const kMemoryMsg = "not enough memory";

// Globals the host may not register over: the shim owns them.
const char* const kReserved[] = {"print", "warn", "require", "util", "os", "debug"};

// Luau source run once before sealing. Pure Lua; everything else is native.
const char* const kPrelude =
    "util = {}\n"
    "function util.clamp(x, lo, hi)\n"
    "  if x < lo then return lo end\n"
    "  if x > hi then return hi end\n"
    "  return x\n"
    "end\n"
    "function util.trim(s)\n"
    "  local r = string.gsub(s, '^%s+', '')\n"
    "  r = string.gsub(r, '%s+$', '')\n"
    "  return r\n"
    "end\n"
    "function util.split(s, sep)\n"
    "  if sep == '' then error('util.split: empty separator') end\n"
    "  local out, start = {}, 1\n"
    "  while true do\n"
    "    local i, j = string.find(s, sep, start, true)\n"
    "    if not i then break end\n"
    "    table.insert(out, string.sub(s, start, i - 1))\n"
    "    start = j + 1\n"
    "  end\n"
    "  table.insert(out, string.sub(s, start))\n"
    "  return out\n"
    "end\n";

using Clock = std::chrono::steady_clock;

} // namespace

// The state of one VM: the opaque rl_vm of rusty_luau.h.
struct rl_vm {
    lua_State* L = nullptr;   // main state: setup, prelude, registration
    lua_State* mod = nullptr; // thread the mod runs on (its globals are a sandboxed proxy)
    rl_config cfg{};

    size_t used = 0; // bytes held, as counted by the allocator
    size_t limit = 0;
    bool mem_refused = false; // the allocator refused a block since the last call

    bool sealed = false;
    bool budget_on = false;
    bool budget_hit = false;
    Clock::time_point deadline{};
    unsigned ticks = 0;

    uint32_t next_handle = 1;
    std::vector<uint8_t> args;              // encoded arguments of the host call in progress
    std::vector<uint8_t> result;            // encoded result of the last rl_call
    std::string error;                      // message of the last failed call
    std::vector<std::string> locked_tables; // "rusty", "rusty.status", ...: read-only at seal
};

namespace {

using Vm = rl_vm;

Vm* vm_of(lua_State* L) { return static_cast<Vm*>(lua_callbacks(L)->userdata); }

// ---------------------------------------------------------------------------------------------
// Memory: every block the VM allocates goes through here, so the cap is exact.

void* alloc_fn(void* ud, void* ptr, size_t osize, size_t nsize)
{
    Vm* vm = static_cast<Vm*>(ud);
    if (!ptr)
        osize = 0; // a new block: osize is not a size
    if (nsize == 0)
    {
        std::free(ptr);
        vm->used -= osize;
        return nullptr;
    }
    if (nsize > osize && vm->used + (nsize - osize) > vm->limit)
    {
        vm->mem_refused = true;
        return nullptr; // the VM raises LUA_ERRMEM
    }
    void* p = std::realloc(ptr, nsize);
    if (p)
        vm->used = vm->used - osize + nsize;
    return p;
}

// ---------------------------------------------------------------------------------------------
// Time budget: the VM calls the interrupt hook at loop back edges and calls. Only the VM's own
// safepoints (gc == -1) may raise; GC steps must not.

void interrupt_cb(lua_State* L, int gc)
{
    if (gc != -1)
        return;
    Vm* vm = vm_of(L);
    if (!vm || !vm->budget_on)
        return;
    if (!vm->budget_hit)
    {
        if (++vm->ticks % kClockEvery != 0)
            return;
        if (Clock::now() < vm->deadline)
            return;
        vm->budget_hit = true;
    }
    lua_pushstring(L, kBudgetMsg);
    lua_error(L); // raises again at every safepoint until the outermost call returns
}

// ---------------------------------------------------------------------------------------------
// Encoding helpers (little-endian integers, f64 as in memory on x86/x64).

void put_u8(std::vector<uint8_t>& b, uint8_t v) { b.push_back(v); }

void put_u32(std::vector<uint8_t>& b, uint32_t v)
{
    for (int i = 0; i < 4; ++i)
        b.push_back(uint8_t(v >> (8 * i)));
}

void put_f64(std::vector<uint8_t>& b, double d)
{
    uint8_t tmp[8];
    std::memcpy(tmp, &d, 8);
    b.insert(b.end(), tmp, tmp + 8);
}

// u32 length + bytes, no tag (map keys, the payload of a string value).
bool put_raw_string(std::vector<uint8_t>& b, const char* s, size_t n, std::string& err)
{
    if (n > 0xFFFFFFFFu)
    {
        err = "string too long for the host";
        return false;
    }
    put_u32(b, uint32_t(n));
    b.insert(b.end(), s, s + n);
    return true;
}

struct Reader {
    const uint8_t* p;
    const uint8_t* end;

    size_t left() const { return size_t(end - p); }
    bool u8(uint8_t& v)
    {
        if (left() < 1)
            return false;
        v = *p++;
        return true;
    }
    bool u32(uint32_t& v)
    {
        if (left() < 4)
            return false;
        v = 0;
        for (int i = 0; i < 4; ++i)
            v |= uint32_t(p[i]) << (8 * i);
        p += 4;
        return true;
    }
    bool f64(double& d)
    {
        if (left() < 8)
            return false;
        std::memcpy(&d, p, 8);
        p += 8;
        return true;
    }
    bool raw_string(const char*& s, size_t& n)
    {
        uint32_t len = 0;
        if (!u32(len) || left() < len)
            return false;
        s = reinterpret_cast<const char*>(p);
        n = len;
        p += len;
        return true;
    }
};

// ---------------------------------------------------------------------------------------------
// Lua value -> encoding. The stack is balanced on return, success or not.

bool encode(lua_State* L, int idx, std::vector<uint8_t>& b, int depth, std::string& err);

// Two passes: count the entries, then check that the keys are exactly 1..n (a list).
bool encode_table(lua_State* L, int idx, std::vector<uint8_t>& b, int depth, std::string& err)
{
    uint32_t n = 0;
    bool integral = true;
    double maxkey = 0;
    lua_pushnil(L);
    while (lua_next(L, idx) != 0)
    {
        ++n;
        int t = lua_type(L, -2);
        if (t == LUA_TNUMBER || t == LUA_TINTEGER)
        {
            double k = lua_tonumberx(L, -2, nullptr); // never lua_tolstring on a key during lua_next
            if (k < 1 || k > 4294967295.0 || k != double(uint32_t(k)))
                integral = false;
            else if (k > maxkey)
                maxkey = k;
        }
        else
        {
            integral = false;
        }
        lua_pop(L, 1);
    }

    if (integral && maxkey <= double(n))
    {
        put_u8(b, kList);
        put_u32(b, n);
        for (uint32_t i = 1; i <= n; ++i)
        {
            lua_rawgeti(L, idx, int(i));
            bool ok = encode(L, -1, b, depth + 1, err);
            lua_pop(L, 1);
            if (!ok)
                return false;
        }
        return true;
    }

    put_u8(b, kMap);
    put_u32(b, n);
    lua_pushnil(L);
    while (lua_next(L, idx) != 0)
    {
        if (lua_type(L, -2) != LUA_TSTRING)
        {
            err = "table keys must be strings (or the sequence 1..n)";
            lua_pop(L, 2);
            return false;
        }
        size_t klen = 0;
        const char* key = lua_tolstring(L, -2, &klen);
        if (!put_raw_string(b, key, klen, err) || !encode(L, -1, b, depth + 1, err))
        {
            lua_pop(L, 2);
            return false;
        }
        lua_pop(L, 1);
    }
    return true;
}

// A function crosses as a handle. The same function keeps its handle while it is alive.
bool encode_function(lua_State* L, int idx, std::vector<uint8_t>& b)
{
    lua_getfield(L, LUA_REGISTRYINDEX, kRegIds); // [ids]
    lua_pushvalue(L, idx);                       // [ids, f]
    lua_rawget(L, -2);                           // [ids, h]
    uint32_t h = 0;
    if (lua_isnumber(L, -1))
    {
        h = uint32_t(lua_tonumberx(L, -1, nullptr));
        lua_pop(L, 2);
    }
    else
    {
        lua_pop(L, 1);                 // [ids]
        h = vm_of(L)->next_handle++;
        lua_pushvalue(L, idx);         // [ids, f]
        lua_pushunsigned(L, h);        // [ids, f, h]
        lua_rawset(L, -3);             // ids[f] = h
        lua_getfield(L, LUA_REGISTRYINDEX, kRegHandles); // [ids, handles]
        lua_pushunsigned(L, h);        // [ids, handles, h]
        lua_pushvalue(L, idx);         // [ids, handles, h, f]
        lua_rawset(L, -3);             // handles[h] = f
        lua_pop(L, 2);
    }
    put_u8(b, kFunction);
    put_u32(b, h);
    return true;
}

bool encode(lua_State* L, int idx, std::vector<uint8_t>& b, int depth, std::string& err)
{
    idx = lua_absindex(L, idx);
    if (depth > kMaxDepth)
    {
        err = "value nested too deeply for the host";
        return false;
    }
    if (!lua_checkstack(L, 6))
    {
        err = "stack overflow";
        return false;
    }
    switch (lua_type(L, idx))
    {
    case LUA_TNIL:
        put_u8(b, kNil);
        return true;
    case LUA_TBOOLEAN:
        put_u8(b, lua_toboolean(L, idx) ? kTrue : kFalse);
        return true;
    case LUA_TNUMBER:
    case LUA_TINTEGER:
        put_u8(b, kNumber);
        put_f64(b, lua_tonumberx(L, idx, nullptr));
        return true;
    case LUA_TSTRING: {
        size_t n = 0;
        const char* s = lua_tolstring(L, idx, &n);
        put_u8(b, kString);
        return put_raw_string(b, s, n, err);
    }
    case LUA_TTABLE:
        return encode_table(L, idx, b, depth, err);
    case LUA_TFUNCTION:
        return encode_function(L, idx, b);
    default:
        err = std::string("a ") + lua_typename(L, lua_type(L, idx)) + " value cannot be passed to the host";
        return false;
    }
}

// ---------------------------------------------------------------------------------------------
// Encoding -> Lua value. decode() pushes exactly one value on success.

bool decode(lua_State* L, Reader& r, int depth, std::string& err);

bool decode_list(lua_State* L, Reader& r, int depth, std::string& err)
{
    uint32_t n = 0;
    if (!r.u32(n) || n > r.left()) // every element takes at least one byte
    {
        err = "malformed list from the host";
        return false;
    }
    lua_createtable(L, int(n), 0);
    int t = lua_gettop(L);
    for (uint32_t i = 1; i <= n; ++i)
    {
        if (!decode(L, r, depth + 1, err))
            return false;
        lua_rawseti(L, t, int(i));
    }
    return true;
}

bool decode_map(lua_State* L, Reader& r, int depth, std::string& err)
{
    uint32_t n = 0;
    if (!r.u32(n) || n > r.left() / 5) // a key takes at least 4 bytes, a value 1
    {
        err = "malformed map from the host";
        return false;
    }
    lua_createtable(L, 0, int(n));
    int t = lua_gettop(L);
    for (uint32_t i = 0; i < n; ++i)
    {
        const char* key = nullptr;
        size_t klen = 0;
        if (!r.raw_string(key, klen))
        {
            err = "malformed map key from the host";
            return false;
        }
        lua_pushlstring(L, key, klen);
        if (!decode(L, r, depth + 1, err))
            return false;
        lua_rawset(L, t); // pops key and value
    }
    return true;
}

bool decode_function(lua_State* L, Reader& r, std::string& err)
{
    uint32_t h = 0;
    if (!r.u32(h))
    {
        err = "malformed function handle from the host";
        return false;
    }
    lua_getfield(L, LUA_REGISTRYINDEX, kRegHandles);
    lua_rawgeti(L, -1, int(h));
    lua_remove(L, -2);
    if (!lua_isfunction(L, -1))
    {
        lua_pop(L, 1);
        err = "the host passed an unknown function handle";
        return false;
    }
    return true;
}

bool decode(lua_State* L, Reader& r, int depth, std::string& err)
{
    if (depth > kMaxDepth)
    {
        err = "value from the host nested too deeply";
        return false;
    }
    if (!lua_checkstack(L, 6))
    {
        err = "stack overflow";
        return false;
    }
    uint8_t tag = 0;
    if (!r.u8(tag))
    {
        err = "malformed value from the host";
        return false;
    }
    double d = 0;
    const char* s = nullptr;
    size_t n = 0;
    switch (tag)
    {
    case kNil:
        lua_pushnil(L);
        return true;
    case kFalse:
        lua_pushboolean(L, 0);
        return true;
    case kTrue:
        lua_pushboolean(L, 1);
        return true;
    case kNumber:
        if (r.f64(d))
        {
            lua_pushnumber(L, d);
            return true;
        }
        break;
    case kString:
        if (r.raw_string(s, n))
        {
            lua_pushlstring(L, s, n);
            return true;
        }
        break;
    case kList:
        return decode_list(L, r, depth, err);
    case kMap:
        return decode_map(L, r, depth, err);
    case kFunction:
        return decode_function(L, r, err);
    default:
        break;
    }
    err = "malformed value from the host";
    return false;
}

// ---------------------------------------------------------------------------------------------
// Host calls. The argument list is encoded in vm->args before the call.

// Returns true with the host's output, or false with the host's message in err.
bool call_host(Vm* vm, uint32_t id, const uint8_t*& out, size_t& out_len, std::string& err)
{
    out = nullptr;
    out_len = 0;
    if (!vm->cfg.host)
    {
        err = "no host";
        return false;
    }
    const uint8_t* o = nullptr;
    size_t olen = 0;
    int rc = vm->cfg.host(vm->cfg.user, id, vm->args.data(), vm->args.size(), &o, &olen);
    if (rc != 0)
    {
        err = (o && olen) ? std::string(reinterpret_cast<const char*>(o), olen) : std::string("host error");
        return false;
    }
    out = o;
    out_len = olen;
    return true;
}

// Replaces vm->args with the list [values from the stack 1..top] (host function calls).
bool encode_stack_args(lua_State* L, Vm* vm, std::string& err)
{
    int n = lua_gettop(L);
    vm->args.clear();
    put_u8(vm->args, kList);
    put_u32(vm->args, uint32_t(n));
    for (int i = 1; i <= n; ++i)
        if (!encode(L, i, vm->args, 1, err))
            return false;
    return true;
}

// Replaces vm->args with the list [one string].
bool encode_one_string(Vm* vm, const char* s, size_t n, std::string& err)
{
    vm->args.clear();
    put_u8(vm->args, kList);
    put_u32(vm->args, 1);
    put_u8(vm->args, kString);
    return put_raw_string(vm->args, s, n, err);
}

// Raises `msg` as a Lua error (lua_error does not return).
[[noreturn]] void raise(lua_State* L, const std::string& msg)
{
    lua_pushlstring(L, msg.data(), msg.size());
    lua_error(L);
    std::abort(); // unreachable: lua_error throws
}

// Lua C function behind a host-backed global; the host id is its upvalue.
int host_thunk(lua_State* L)
{
    Vm* vm = vm_of(L);
    uint32_t id = uint32_t(lua_tounsignedx(L, lua_upvalueindex(1), nullptr));
    std::string err;
    try
    {
        if (encode_stack_args(L, vm, err))
        {
            const uint8_t* out = nullptr;
            size_t out_len = 0;
            if (call_host(vm, id, out, out_len, err))
            {
                if (out_len == 0)
                {
                    lua_pushnil(L);
                    return 1;
                }
                Reader r{out, out + out_len};
                if (decode(L, r, 0, err))
                    return 1;
            }
        }
    }
    catch (const std::bad_alloc&)
    {
        err = "out of memory";
    }
    raise(L, err);
}

// print(...) and warn(...): the arguments joined by tabs go to the host.
int log_to_host(lua_State* L, uint32_t id)
{
    Vm* vm = vm_of(L);
    std::string err;
    try
    {
        std::string line;
        int n = lua_gettop(L);
        for (int i = 1; i <= n; ++i)
        {
            if (i > 1)
                line += '\t';
            size_t len = 0;
            const char* s = luaL_tolstring(L, i, &len);
            line.append(s, len);
            lua_pop(L, 1);
        }
        const uint8_t* out = nullptr;
        size_t out_len = 0;
        if (!encode_one_string(vm, line.data(), line.size(), err) || !call_host(vm, id, out, out_len, err))
            raise(L, err); // err holds the host's message
    }
    catch (const std::bad_alloc&)
    {
        raise(L, "out of memory");
    }
    return 0;
}

int mod_print(lua_State* L) { return log_to_host(L, RL_HOST_PRINT); }
int mod_warn(lua_State* L) { return log_to_host(L, RL_HOST_WARN); }

// Sets (or clears) a flag in a registry table: registry[table][name] = true | nil.
void set_flag(lua_State* L, const char* table, const std::string& name, bool on)
{
    lua_getfield(L, LUA_REGISTRYINDEX, table); // [t]
    lua_pushlstring(L, name.data(), name.size());
    if (on)
        lua_pushboolean(L, 1);
    else
        lua_pushnil(L);
    lua_rawset(L, -3);
    lua_pop(L, 1);
}

bool has_entry(lua_State* L, const char* table, const std::string& name)
{
    lua_getfield(L, LUA_REGISTRYINDEX, table); // [t]
    lua_pushlstring(L, name.data(), name.size());
    lua_rawget(L, -2);
    bool present = !lua_isnil(L, -1);
    lua_pop(L, 2);
    return present;
}

// Module source from the host: [name] in, a string out.
bool fetch_module_source(Vm* vm, const std::string& name, std::string& src, std::string& err)
{
    if (!encode_one_string(vm, name.data(), name.size(), err))
        return false;
    const uint8_t* out = nullptr;
    size_t out_len = 0;
    if (!call_host(vm, RL_HOST_REQUIRE, out, out_len, err))
        return false;
    Reader r{out, out + out_len};
    uint8_t tag = 0;
    const char* s = nullptr;
    size_t n = 0;
    if (!r.u8(tag) || tag != kString || !r.raw_string(s, n))
    {
        err = "the host did not return source text";
        return false;
    }
    src.assign(s, n);
    return true;
}

// "name:line: message". Luau reports a compile error as ":line: message" (no chunk name), so the
// chunk name goes in front of it; "=name" and "@name" give the name without the marker.
std::string located(const char* chunkname, const std::string& err)
{
    const char* name = (chunkname[0] == '=' || chunkname[0] == '@') ? chunkname + 1 : chunkname;
    if (!err.empty() && err[0] == ':')
        return std::string(name) + err;
    return std::string(name) + ": " + err;
}

bool compile_source(const char* src, size_t len, std::string& bytecode, std::string& err)
{
    lua_CompileOptions opts{};
    opts.optimizationLevel = 1;
    opts.debugLevel = 1;
    size_t outsize = 0;
    char* out = luau_compile(src, len, &opts, &outsize);
    if (!out)
    {
        err = "out of memory while compiling";
        return false;
    }
    // A failed compile is bytecode whose first byte is 0, followed by the message.
    bool ok = outsize > 0 && out[0] != 0;
    if (ok)
        bytecode.assign(out, outsize);
    else
        err.assign(out + (outsize > 0 ? 1 : 0), outsize > 0 ? outsize - 1 : 0);
    std::free(out);
    return ok;
}

// require(name): modules come from the host as source. Each runs once; the result is cached.
// They run on the calling thread, which shares the mod's sandboxed globals.
int mod_require(lua_State* L)
{
    Vm* vm = vm_of(L);
    size_t nlen = 0;
    const char* cname = luaL_checklstring(L, 1, &nlen);
    std::string name(cname, nlen);
    std::string src;
    std::string bytecode;
    std::string err;
    try
    {
        lua_getfield(L, LUA_REGISTRYINDEX, kRegModules);
        lua_pushlstring(L, name.data(), name.size());
        lua_rawget(L, -2);
        if (!lua_isnil(L, -1))
            return 1;
        lua_pop(L, 2);

        if (has_entry(L, kRegLoading, name))
            err = "circular require of '" + name + "'";
        else if (!fetch_module_source(vm, name, src, err))
            err = "require '" + name + "': " + err;
        else if (!compile_source(src.data(), src.size(), bytecode, err))
            err = "require '" + name + "': " + err;
    }
    catch (const std::bad_alloc&)
    {
        err = "out of memory";
    }
    if (!err.empty())
        raise(L, err);

    set_flag(L, kRegLoading, name, true);
    std::string chunk = "=" + name;
    int st = luau_load(L, chunk.c_str(), bytecode.data(), bytecode.size(), 0);
    if (st == 0)
        st = lua_pcall(L, 0, 1, 0);
    set_flag(L, kRegLoading, name, false);
    if (st != LUA_OK)
        lua_error(L); // the error object is on top
    if (lua_isnil(L, -1))
    {
        lua_pop(L, 1);
        lua_pushboolean(L, 1);
    }
    lua_getfield(L, LUA_REGISTRYINDEX, kRegModules); // [value, modules]
    lua_pushlstring(L, name.data(), name.size());    // [value, modules, name]
    lua_pushvalue(L, -3);                            // [value, modules, name, value]
    lua_rawset(L, -3);                               // modules[name] = value
    lua_pop(L, 1);
    return 1;
}

// ---------------------------------------------------------------------------------------------
// Jobs: every entry into Lua runs as a job under lua_cpcall. A job reports its own failures in
// `code`/`err`; Lua errors come back as the status of lua_cpcall.

enum class Op { Setup, Register, Seal, Run, Call, Release, Collect };

struct Job {
    Op op = Op::Setup;
    Vm* vm = nullptr;
    std::string path;       // Register: dotted host path
    uint32_t id = 0;        // Register: host id; Call and Release: handle
    const char* chunkname = nullptr;       // Run
    const std::string* bytecode = nullptr; // Run
    const uint8_t* args = nullptr;         // Call: encoded argument list
    size_t args_len = 0;
    int code = RL_OK; // failure decided by the job itself
    std::string err;
    lua_State* mod = nullptr; // Seal: the thread created for the mod
};

std::vector<std::string> split_path(const std::string& path)
{
    std::vector<std::string> parts;
    size_t start = 0;
    for (;;)
    {
        size_t dot = path.find('.', start);
        parts.push_back(path.substr(start, dot == std::string::npos ? std::string::npos : dot - start));
        if (dot == std::string::npos)
            return parts;
        start = dot + 1;
    }
}

std::string join_prefix(const std::vector<std::string>& parts, size_t count)
{
    std::string out;
    for (size_t i = 0; i < count; ++i)
    {
        if (i)
            out += '.';
        out += parts[i];
    }
    return out;
}

void do_setup(lua_State* L)
{
    luaL_openlibs(L);
    lua_pushnil(L);
    lua_setfield(L, LUA_GLOBALSINDEX, "os");
    lua_pushnil(L);
    lua_setfield(L, LUA_GLOBALSINDEX, "debug");
    const char* const tables[] = {kRegHandles, kRegIds, kRegModules, kRegLoading};
    for (const char* t : tables)
    {
        lua_createtable(L, 0, 0);
        lua_setfield(L, LUA_REGISTRYINDEX, t);
    }
}

// Creates the tables on the way to `path` and stores a host-backed function at the end.
void do_register(lua_State* L, Job& job)
{
    std::vector<std::string> parts = split_path(job.path);
    lua_pushvalue(L, LUA_GLOBALSINDEX); // [cur]
    for (size_t i = 0; i + 1 < parts.size(); ++i)
    {
        lua_getfield(L, -1, parts[i].c_str()); // [cur, next]
        if (lua_isnil(L, -1))
        {
            lua_pop(L, 1);
            lua_createtable(L, 0, 0);          // [cur, new]
            lua_pushvalue(L, -1);              // [cur, new, new]
            lua_setfield(L, -3, parts[i].c_str()); // cur[part] = new
        }
        else if (!lua_istable(L, -1))
        {
            job.code = RL_ERR_USAGE;
            job.err = "'" + join_prefix(parts, i + 1) + "' is not a table";
            lua_pop(L, 2);
            return;
        }
        lua_remove(L, -2); // [next]
    }
    lua_pushunsigned(L, job.id);
    lua_pushcclosurek(L, host_thunk, nullptr, 1, nullptr); // [tbl, fn]
    lua_setfield(L, -2, parts.back().c_str());
    lua_pop(L, 1);
}

void do_prelude(lua_State* L, Job& job)
{
    std::string bytecode;
    if (!compile_source(kPrelude, std::strlen(kPrelude), bytecode, job.err))
    {
        job.code = RL_ERR_INTERNAL;
        job.err = "prelude does not compile: " + job.err;
        return;
    }
    int st = luau_load(L, "=prelude", bytecode.data(), bytecode.size(), 0);
    if (st != 0)
        lua_error(L);
    lua_call(L, 0, 0);
}

// Makes the table at a dotted path read-only (the registered API).
void lock_table(lua_State* L, const std::string& path)
{
    int base = lua_gettop(L);
    lua_pushvalue(L, LUA_GLOBALSINDEX);
    size_t start = 0;
    for (;;)
    {
        size_t dot = path.find('.', start);
        std::string part = path.substr(start, dot == std::string::npos ? std::string::npos : dot - start);
        lua_getfield(L, -1, part.c_str());
        if (!lua_istable(L, -1))
            break;
        lua_remove(L, -2);
        if (dot == std::string::npos)
        {
            lua_setreadonly(L, -1, 1);
            break;
        }
        start = dot + 1;
    }
    lua_settop(L, base);
}

void do_seal(lua_State* L, Job& job)
{
    lua_pushcclosurek(L, mod_print, nullptr, 0, nullptr);
    lua_setfield(L, LUA_GLOBALSINDEX, "print");
    lua_pushcclosurek(L, mod_warn, nullptr, 0, nullptr);
    lua_setfield(L, LUA_GLOBALSINDEX, "warn");
    lua_pushcclosurek(L, mod_require, nullptr, 0, nullptr);
    lua_setfield(L, LUA_GLOBALSINDEX, "require");

    do_prelude(L, job);
    if (job.code != RL_OK)
        return;

    for (const std::string& path : job.vm->locked_tables)
        lock_table(L, path);
    luaL_sandbox(L); // libraries and globals read-only; globals become an immutable env

    // The mod runs on its own thread whose globals are a writable proxy over the read-only ones.
    lua_State* mod = lua_newthread(L);
    lua_setfield(L, LUA_REGISTRYINDEX, kRegThread); // anchors the thread
    luaL_sandboxthread(mod);
    job.mod = mod;
}

void do_run(lua_State* L, const Job& job)
{
    int st = luau_load(L, job.chunkname, job.bytecode->data(), job.bytecode->size(), 0);
    if (st != 0)
        lua_error(L); // the message is on top
    lua_call(L, 0, 0);
}

// Pops the function behind `handle` onto the stack; false if there is none.
bool push_handle(lua_State* L, uint32_t handle)
{
    lua_getfield(L, LUA_REGISTRYINDEX, kRegHandles);
    lua_rawgeti(L, -1, int(handle));
    lua_remove(L, -2);
    if (lua_isfunction(L, -1))
        return true;
    lua_pop(L, 1);
    return false;
}

void do_call(lua_State* L, Job& job)
{
    Reader r{job.args, job.args + job.args_len};
    uint8_t tag = 0;
    uint32_t n = 0;
    if (!r.u8(tag) || tag != kList || !r.u32(n) || n > r.left())
    {
        job.code = RL_ERR_USAGE;
        job.err = "malformed argument list";
        return;
    }
    if (!lua_checkstack(L, int(n) + 8))
    {
        job.code = RL_ERR_USAGE;
        job.err = "too many arguments";
        return;
    }
    if (!push_handle(L, job.id))
    {
        job.code = RL_ERR_USAGE;
        job.err = "unknown function handle";
        return;
    }
    for (uint32_t i = 0; i < n; ++i)
    {
        if (!decode(L, r, 1, job.err))
        {
            job.code = RL_ERR_USAGE;
            return;
        }
    }
    lua_call(L, int(n), LUA_MULTRET);

    // Stack: [job, results...]. Only the first result goes back to the host.
    Vm* vm = job.vm;
    vm->result.clear();
    if (lua_gettop(L) >= 2 && !encode(L, 2, vm->result, 0, job.err))
    {
        vm->result.clear();
        job.code = RL_ERR_RUNTIME;
    }
}

// Removes a handle: the function is no longer kept alive by the registry.
void do_release(lua_State* L, uint32_t handle)
{
    lua_getfield(L, LUA_REGISTRYINDEX, kRegHandles); // [H]
    lua_pushunsigned(L, handle);                     // [H, h]
    lua_rawget(L, -2);                               // [H, fn]
    if (lua_isfunction(L, -1))
    {
        lua_getfield(L, LUA_REGISTRYINDEX, kRegIds); // [H, fn, I]
        lua_pushvalue(L, -2);                        // [H, fn, I, fn]
        lua_pushnil(L);
        lua_rawset(L, -3);                           // I[fn] = nil
        lua_pop(L, 1);                               // [H, fn]
        lua_pushunsigned(L, handle);                 // [H, fn, h]
        lua_pushnil(L);
        lua_rawset(L, -4);                           // H[h] = nil
    }
    lua_settop(L, 0);
}

int job_entry(lua_State* L)
{
    Job* job = static_cast<Job*>(lua_touserdata(L, 1));
    try
    {
        switch (job->op)
        {
        case Op::Setup:
            do_setup(L);
            break;
        case Op::Register:
            do_register(L, *job);
            break;
        case Op::Seal:
            do_seal(L, *job);
            break;
        case Op::Run:
            do_run(L, *job);
            break;
        case Op::Call:
            do_call(L, *job);
            break;
        case Op::Release:
            do_release(L, job->id);
            break;
        case Op::Collect:
            lua_gc(L, LUA_GCCOLLECT, 0);
            break;
        }
    }
    catch (const std::bad_alloc&)
    {
        job->code = RL_ERR_MEMORY;
        job->err = kMemoryMsg;
    }
    return 0;
}

std::string top_message(lua_State* L)
{
    size_t n = 0;
    const char* s = lua_tolstring(L, -1, &n);
    if (s)
        return std::string(s, n);
    return std::string("(error object is a ") + lua_typename(L, lua_type(L, -1)) + " value)";
}

int fail(Vm* vm, int code, const std::string& msg)
{
    vm->error = msg;
    return code;
}

void begin(Vm* vm)
{
    vm->error.clear();
    vm->mem_refused = false;
    vm->budget_hit = false;
}

// Runs one job on `L` and maps its outcome to a status code; sets the error message on failure.
int run_job(Vm* vm, lua_State* L, Job& job)
{
    int base = lua_gettop(L);
    int st = lua_cpcall(L, job_entry, &job);
    int rc = RL_OK;
    std::string message;
    if (job.code != RL_OK)
    {
        rc = job.code;
        message = job.err;
    }
    else if (st != LUA_OK)
    {
        message = top_message(L);
        rc = (st == LUA_ERRMEM || (vm->mem_refused && message == kMemoryMsg)) ? RL_ERR_MEMORY : RL_ERR_RUNTIME;
    }
    lua_settop(L, base);
    if (rc != RL_OK)
        vm->error = message;
    return rc;
}

// Runs a job on the mod's thread with the time budget armed (0 = no budget).
int run_guarded(Vm* vm, uint32_t budget_ms, Job& job)
{
    vm->budget_on = budget_ms != 0;
    if (vm->budget_on)
        vm->deadline = Clock::now() + std::chrono::milliseconds(budget_ms);
    int rc = run_job(vm, vm->mod, job);
    vm->budget_on = false;
    if (vm->budget_hit)
    {
        vm->error = kBudgetMsg;
        return RL_ERR_BUDGET;
    }
    return rc;
}

void destroy(Vm* vm)
{
    if (vm->L)
        lua_close(vm->L);
    delete vm;
}

} // namespace

// ---------------------------------------------------------------------------------------------
// The C ABI.

RL_EXPORT uint32_t rl_abi_version(void) { return RL_ABI_VERSION; }

RL_EXPORT const char* rl_luau_version(void) { return "0.745"; }

RL_EXPORT rl_vm* rl_create(const rl_config* config)
{
    Vm* vm = nullptr;
    try
    {
        vm = new Vm();
        if (config)
            vm->cfg = *config;
        vm->limit = vm->cfg.memory_limit ? vm->cfg.memory_limit : kDefaultMemory;
        vm->L = lua_newstate(alloc_fn, vm);
        if (!vm->L)
        {
            destroy(vm);
            return nullptr;
        }
        lua_callbacks(vm->L)->userdata = vm;
        lua_callbacks(vm->L)->interrupt = interrupt_cb;
        Job job;
        job.op = Op::Setup;
        job.vm = vm;
        if (run_job(vm, vm->L, job) != RL_OK)
        {
            destroy(vm);
            return nullptr;
        }
        return vm;
    }
    catch (...)
    {
        if (vm)
            destroy(vm);
        return nullptr;
    }
}

RL_EXPORT void rl_destroy(rl_vm* h)
{
    if (h)
        destroy(h);
}

RL_EXPORT int rl_register(rl_vm* h, const char* path, uint32_t id)
{
    Vm* vm = h;
    if (!vm || !path)
        return RL_ERR_USAGE;
    try
    {
        begin(vm);
        if (vm->sealed)
            return fail(vm, RL_ERR_USAGE, "rl_register after rl_seal");
        std::vector<std::string> parts = split_path(path);
        for (const std::string& p : parts)
            if (p.empty())
                return fail(vm, RL_ERR_USAGE, std::string("bad host path '") + path + "'");
        for (const char* reserved : kReserved)
            if (parts[0] == reserved)
                return fail(vm, RL_ERR_USAGE, std::string("'") + parts[0] + "' is reserved by the engine");

        Job job;
        job.op = Op::Register;
        job.vm = vm;
        job.path = path;
        job.id = id;
        int rc = run_job(vm, vm->L, job);
        if (rc != RL_OK)
            return rc;
        for (size_t i = 1; i < parts.size(); ++i)
            vm->locked_tables.push_back(join_prefix(parts, i));
        return RL_OK;
    }
    catch (...)
    {
        return fail(vm, RL_ERR_INTERNAL, "internal error (C++ exception in the engine)");
    }
}

RL_EXPORT int rl_seal(rl_vm* h)
{
    Vm* vm = h;
    if (!vm)
        return RL_ERR_USAGE;
    try
    {
        begin(vm);
        if (vm->sealed)
            return fail(vm, RL_ERR_USAGE, "rl_seal called twice");
        Job job;
        job.op = Op::Seal;
        job.vm = vm;
        int rc = run_job(vm, vm->L, job);
        if (rc != RL_OK)
            return rc;
        vm->mod = job.mod;
        vm->sealed = true;
        return RL_OK;
    }
    catch (...)
    {
        return fail(vm, RL_ERR_INTERNAL, "internal error (C++ exception in the engine)");
    }
}

RL_EXPORT int rl_run(rl_vm* h, const char* chunkname, const char* src, size_t len, uint32_t budget_ms)
{
    Vm* vm = h;
    if (!vm || !chunkname || (!src && len))
        return RL_ERR_USAGE;
    try
    {
        begin(vm);
        if (!vm->sealed)
            return fail(vm, RL_ERR_USAGE, "rl_run before rl_seal");
        std::string bytecode;
        std::string err;
        if (!compile_source(src ? src : "", len, bytecode, err))
            return fail(vm, RL_ERR_COMPILE, located(chunkname, err));
        Job job;
        job.op = Op::Run;
        job.vm = vm;
        job.chunkname = chunkname;
        job.bytecode = &bytecode;
        return run_guarded(vm, budget_ms, job);
    }
    catch (...)
    {
        return fail(vm, RL_ERR_INTERNAL, "internal error (C++ exception in the engine)");
    }
}

RL_EXPORT int rl_call(rl_vm* h, uint32_t handle, const uint8_t* args, size_t args_len, uint32_t budget_ms,
                      const uint8_t** out, size_t* out_len)
{
    Vm* vm = h;
    if (out)
        *out = nullptr;
    if (out_len)
        *out_len = 0;
    if (!vm || (!args && args_len))
        return RL_ERR_USAGE;
    try
    {
        begin(vm);
        if (!vm->sealed)
            return fail(vm, RL_ERR_USAGE, "rl_call before rl_seal");
        Job job;
        job.op = Op::Call;
        job.vm = vm;
        job.id = handle;
        job.args = args;
        job.args_len = args_len;
        int rc = run_guarded(vm, budget_ms, job);
        if (rc == RL_OK && out && out_len)
        {
            *out = vm->result.empty() ? nullptr : vm->result.data();
            *out_len = vm->result.size();
        }
        return rc;
    }
    catch (...)
    {
        return fail(vm, RL_ERR_INTERNAL, "internal error (C++ exception in the engine)");
    }
}

RL_EXPORT void rl_release(rl_vm* h, uint32_t handle)
{
    Vm* vm = h;
    if (!vm)
        return;
    try
    {
        Job job;
        job.op = Op::Release;
        job.vm = vm;
        job.id = handle;
        run_job(vm, vm->L, job);
    }
    catch (...)
    {
    }
}

RL_EXPORT const char* rl_last_error(rl_vm* h) { return h ? h->error.c_str() : ""; }

RL_EXPORT size_t rl_memory_used(rl_vm* h) { return h ? h->used : 0; }

RL_EXPORT void rl_collect(rl_vm* h)
{
    Vm* vm = h;
    if (!vm)
        return;
    try
    {
        Job job;
        job.op = Op::Collect;
        job.vm = vm;
        run_job(vm, vm->L, job);
    }
    catch (...)
    {
    }
}
