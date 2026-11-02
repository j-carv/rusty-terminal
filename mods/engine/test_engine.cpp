// Engine test (scripts/test-luau-engine.sh): loads rusty-luau.dll the way rterm.exe will
// (LoadLibrary + GetProcAddress) and checks the C ABI of rusty_luau.h with real Luau scripts.
// Built with mingw-w64 and run under Wine. Exit code 0 means every check passed.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>

#include "rusty_luau.h"

#include <chrono>
#include <cstdio>
#include <cstring>
#include <map>
#include <string>
#include <utility>
#include <vector>

namespace {

// Host ids of the test host (the reserved RL_HOST_* ids are the engine's).
constexpr uint32_t kAdd = 1, kEcho = 2, kOn = 3, kFail = 4, kMap = 5, kList = 6;

int g_pass = 0;
int g_fail = 0;

void check(bool ok, const char* what, int line)
{
    if (ok)
    {
        ++g_pass;
        return;
    }
    ++g_fail;
    std::printf("  FAIL line %d: %s\n", line, what);
}
#define CHECK(cond) check((cond), #cond, __LINE__)

bool contains(const std::string& s, const char* what) { return s.find(what) != std::string::npos; }

// ---------------------------------------------------------------------------------------------
// The exports, resolved like rterm.exe does.

struct Api {
    uint32_t (*abi_version)(void);
    const char* (*luau_version)(void);
    rl_vm* (*create)(const rl_config*);
    void (*destroy)(rl_vm*);
    int (*reg)(rl_vm*, const char*, uint32_t);
    int (*seal)(rl_vm*);
    int (*run)(rl_vm*, const char*, const char*, size_t, uint32_t);
    int (*call)(rl_vm*, uint32_t, const uint8_t*, size_t, uint32_t, const uint8_t**, size_t*);
    void (*release)(rl_vm*, uint32_t);
    const char* (*last_error)(rl_vm*);
    size_t (*memory_used)(rl_vm*);
    void (*collect)(rl_vm*);
};

Api api;

bool load_api(const char* dll)
{
    HMODULE h = LoadLibraryA(dll);
    if (!h)
    {
        std::printf("cannot load %s (error %lu)\n", dll, GetLastError());
        return false;
    }
    bool ok = true;
#define LOAD(field, sym)                                                                   \
    do                                                                                     \
    {                                                                                      \
        api.field = reinterpret_cast<decltype(api.field)>(reinterpret_cast<void*>(GetProcAddress(h, sym))); \
        if (!api.field)                                                                    \
        {                                                                                  \
            std::printf("missing export %s\n", sym);                                       \
            ok = false;                                                                    \
        }                                                                                  \
    } while (0)
    LOAD(abi_version, "rl_abi_version");
    LOAD(luau_version, "rl_luau_version");
    LOAD(create, "rl_create");
    LOAD(destroy, "rl_destroy");
    LOAD(reg, "rl_register");
    LOAD(seal, "rl_seal");
    LOAD(run, "rl_run");
    LOAD(call, "rl_call");
    LOAD(release, "rl_release");
    LOAD(last_error, "rl_last_error");
    LOAD(memory_used, "rl_memory_used");
    LOAD(collect, "rl_collect");
#undef LOAD
    return ok;
}

// ---------------------------------------------------------------------------------------------
// Encoding (the test side of rusty_luau.h).

void w8(std::vector<uint8_t>& b, uint8_t v) { b.push_back(v); }

void w32(std::vector<uint8_t>& b, uint32_t v)
{
    for (int i = 0; i < 4; ++i)
        b.push_back(uint8_t(v >> (8 * i)));
}

void wnum(std::vector<uint8_t>& b, double d)
{
    uint8_t t[8];
    std::memcpy(t, &d, 8);
    b.insert(b.end(), t, t + 8);
}

void wraw(std::vector<uint8_t>& b, const std::string& s)
{
    w32(b, uint32_t(s.size()));
    b.insert(b.end(), s.begin(), s.end());
}

void wstr(std::vector<uint8_t>& b, const std::string& s)
{
    w8(b, 4);
    wraw(b, s);
}

struct In {
    const uint8_t* p;
    const uint8_t* end;
    bool u8(uint8_t& v)
    {
        if (p >= end)
            return false;
        v = *p++;
        return true;
    }
    bool u32(uint32_t& v)
    {
        if (end - p < 4)
            return false;
        v = 0;
        for (int i = 0; i < 4; ++i)
            v |= uint32_t(p[i]) << (8 * i);
        p += 4;
        return true;
    }
    bool raw(std::string& s)
    {
        uint32_t n = 0;
        if (!u32(n) || uint32_t(end - p) < n)
            return false;
        s.assign(reinterpret_cast<const char*>(p), n);
        p += n;
        return true;
    }
};

// A decoded value (what the host sees of a Lua value).
struct TV {
    uint8_t tag = 0;
    double num = 0;
    std::string str;
    uint32_t handle = 0;
    std::vector<TV> items;
    std::vector<std::pair<std::string, TV>> fields;
};

bool parse(In& r, TV& v)
{
    if (!r.u8(v.tag))
        return false;
    switch (v.tag)
    {
    case 0:
    case 1:
    case 2:
        return true;
    case 3: {
        if (r.end - r.p < 8)
            return false;
        std::memcpy(&v.num, r.p, 8);
        r.p += 8;
        return true;
    }
    case 4:
        return r.raw(v.str);
    case 5: {
        uint32_t n = 0;
        if (!r.u32(n))
            return false;
        for (uint32_t i = 0; i < n; ++i)
        {
            TV c;
            if (!parse(r, c))
                return false;
            v.items.push_back(c);
        }
        return true;
    }
    case 6: {
        uint32_t n = 0;
        if (!r.u32(n))
            return false;
        for (uint32_t i = 0; i < n; ++i)
        {
            std::string k;
            TV c;
            if (!r.raw(k) || !parse(r, c))
                return false;
            v.fields.emplace_back(k, c);
        }
        return true;
    }
    case 7:
        return r.u32(v.handle);
    }
    return false;
}

// ---------------------------------------------------------------------------------------------
// The test host: what the scripts can call, and what they print.

struct Host {
    std::string prints;
    std::string warns;
    std::vector<uint8_t> out;
    std::map<std::string, uint32_t> handles; // rusty.on(name, fn) records the handle
};

int host_fn(void* user, uint32_t id, const uint8_t* args, size_t len, const uint8_t** out, size_t* out_len)
{
    Host* h = static_cast<Host*>(user);
    h->out.clear();
    std::string error;
    In r{args, args + len};
    TV list;
    if (!parse(r, list) || list.tag != 5)
    {
        error = "bad argument list";
    }
    else
    {
        const std::vector<TV>& a = list.items;
        switch (id)
        {
        case kAdd:
            if (a.size() == 2 && a[0].tag == 3 && a[1].tag == 3)
            {
                w8(h->out, 3);
                wnum(h->out, a[0].num + a[1].num);
            }
            else
            {
                error = "add needs two numbers";
            }
            break;
        case kEcho:
            h->out.assign(args, args + len); // the list of the arguments, as they came
            break;
        case kOn:
            if (a.size() == 2 && a[0].tag == 4 && a[1].tag == 7)
                h->handles[a[0].str] = a[1].handle;
            else
                error = "on needs a name and a function";
            break;
        case kFail:
            error = "host says no";
            break;
        case kMap:
            w8(h->out, 6);
            w32(h->out, 2);
            wraw(h->out, "k");
            wstr(h->out, "v");
            wraw(h->out, "n");
            w8(h->out, 3);
            wnum(h->out, 2);
            break;
        case kList:
            w8(h->out, 5);
            w32(h->out, 3);
            w8(h->out, 3);
            wnum(h->out, 1);
            wstr(h->out, "two");
            w8(h->out, 2);
            break;
        case RL_HOST_PRINT:
            if (a.size() == 1 && a[0].tag == 4)
                h->prints += a[0].str + "\n";
            break;
        case RL_HOST_WARN:
            if (a.size() == 1 && a[0].tag == 4)
                h->warns += a[0].str + "\n";
            break;
        case RL_HOST_REQUIRE:
            if (a.size() != 1 || a[0].tag != 4)
                error = "bad require";
            else if (a[0].str == "lib")
                wstr(h->out, "return { value = 42 }");
            else if (a[0].str == "bad")
                wstr(h->out, "return = =");
            else if (a[0].str == "loop")
                wstr(h->out, "require('loop')\nreturn 1");
            else
                error = "no such module: " + a[0].str;
            break;
        default:
            error = "unknown host id";
            break;
        }
    }
    if (!error.empty())
    {
        h->out.assign(error.begin(), error.end());
        *out = h->out.data();
        *out_len = h->out.size();
        return 1;
    }
    *out = h->out.empty() ? nullptr : h->out.data();
    *out_len = h->out.size();
    return 0;
}

// One VM with the test host's API, sealed unless asked otherwise.
struct Engine {
    Host host;
    rl_vm* vm = nullptr;
    bool ok = false;

    explicit Engine(size_t memory = 0, bool seal = true)
    {
        rl_config cfg{};
        cfg.memory_limit = memory;
        cfg.host = host_fn;
        cfg.user = &host;
        vm = api.create(&cfg);
        if (!vm)
            return;
        api.reg(vm, "rusty.add", kAdd);
        api.reg(vm, "rusty.echo", kEcho);
        api.reg(vm, "rusty.on", kOn);
        api.reg(vm, "rusty.fail", kFail);
        api.reg(vm, "rusty.map", kMap);
        api.reg(vm, "rusty.list", kList);
        ok = !seal || api.seal(vm) == RL_OK;
    }
    ~Engine()
    {
        if (vm)
            api.destroy(vm);
    }
    Engine(const Engine&) = delete;
    Engine& operator=(const Engine&) = delete;

    int run(const char* src, uint32_t budget = 5000) { return api.run(vm, "=mod", src, std::strlen(src), budget); }
    std::string error() const { return api.last_error(vm); }
    std::string take_prints()
    {
        std::string s = host.prints;
        host.prints.clear();
        return s;
    }
};

int call(Engine& e, uint32_t handle, const std::vector<uint8_t>& args, std::vector<uint8_t>& result,
         uint32_t budget = 2000)
{
    const uint8_t* out = nullptr;
    size_t n = 0;
    int rc = api.call(e.vm, handle, args.data(), args.size(), budget, &out, &n);
    result.clear();
    if (rc == RL_OK && out)
        result.assign(out, out + n);
    return rc;
}

std::vector<uint8_t> no_args()
{
    std::vector<uint8_t> a;
    w8(a, 5);
    w32(a, 0);
    return a;
}

double elapsed_ms(std::chrono::steady_clock::time_point since)
{
    return std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - since).count();
}

// ---------------------------------------------------------------------------------------------
// Tests.

void test_abi()
{
    std::printf("abi\n");
    CHECK(api.abi_version() == RL_ABI_VERSION);
    CHECK(std::strcmp(api.luau_version(), "0.745") == 0);
    Engine e;
    CHECK(e.vm != nullptr && e.ok);
    CHECK(api.memory_used(e.vm) > 0 && api.memory_used(e.vm) < (size_t(8) << 20));
    std::printf("  memory at rest: %zu bytes\n", api.memory_used(e.vm));
    CHECK(api.last_error(nullptr)[0] == '\0');
}

void test_run_and_host_functions()
{
    std::printf("run and host functions\n");
    Engine e;
    CHECK(e.run("print(rusty.add(2, 3), rusty.add(0.5, 0.25))") == RL_OK);
    CHECK(e.take_prints() == "5\t0.75\n");
    CHECK(e.run("return 1, 2, 3") == RL_OK); // values returned by a main chunk are dropped
    CHECK(e.run("rusty.add('x', 1)") == RL_ERR_RUNTIME);
    CHECK(contains(e.error(), "add needs two numbers"));
    CHECK(e.run("return 1") == RL_OK && e.error().empty());
    CHECK(e.run("warn('careful', 1)") == RL_OK && e.host.warns == "careful\t1\n");
}

void test_tables_across_the_boundary()
{
    std::printf("tables across the boundary\n");
    Engine e;
    CHECK(e.run("local t = rusty.echo({1, 2, 3}, {k = 'v'})\nprint(#t, t[1][3], t[2].k)") == RL_OK);
    CHECK(e.take_prints() == "2\t3\tv\n");
    CHECK(e.run("local m = rusty.map(); local l = rusty.list()\n"
                "print(m.k, m.n, #l, l[2], l[3])") == RL_OK);
    CHECK(e.take_prints() == "v\t2\t3\ttwo\ttrue\n");
    CHECK(e.run("rusty.echo({1, 2, k = 'x'})") == RL_ERR_RUNTIME);
    CHECK(contains(e.error(), "keys must be strings"));
}

void test_call_lua_function()
{
    std::printf("calling a Lua function\n");
    Engine e;
    CHECK(e.run("rusty.on('greet', function(name, n, flag)\n"
                "  return 'hi ' .. name .. n, not flag, {n}\n"
                "end)\n"
                "rusty.on('nothing', function() end)\n"
                "rusty.on('boom', function() error('kaboom') end)") == RL_OK);
    uint32_t greet = e.host.handles["greet"];
    uint32_t nothing = e.host.handles["nothing"];
    uint32_t boom = e.host.handles["boom"];
    CHECK(greet != 0 && nothing != 0 && boom != 0);

    std::vector<uint8_t> args;
    w8(args, 5);
    w32(args, 3);
    wstr(args, "bob");
    w8(args, 3);
    wnum(args, 3);
    w8(args, 1);
    std::vector<uint8_t> res;
    CHECK(call(e, greet, args, res) == RL_OK);
    CHECK(res.size() == 1 + 4 + 7 && res[0] == 4 && std::string(res.begin() + 5, res.end()) == "hi bob3");

    CHECK(call(e, nothing, no_args(), res) == RL_OK && res.empty());
    CHECK(call(e, boom, no_args(), res) == RL_ERR_RUNTIME && contains(api.last_error(e.vm), "kaboom"));
    CHECK(call(e, 999, no_args(), res) == RL_ERR_USAGE);
    std::vector<uint8_t> bad;
    wstr(bad, "not a list");
    CHECK(call(e, greet, bad, res) == RL_ERR_USAGE);

    api.release(e.vm, greet);
    CHECK(call(e, greet, args, res) == RL_ERR_USAGE);
}

void test_errors()
{
    std::printf("errors\n");
    Engine e;
    CHECK(e.run("local x = = 1") == RL_ERR_COMPILE);
    CHECK(contains(e.error(), "mod:1: Expected"));
    std::printf("  syntax error message: %s\n", e.error().c_str());
    CHECK(e.run("error('boom')") == RL_ERR_RUNTIME && contains(e.error(), "boom"));
    CHECK(e.run("rusty.fail()") == RL_ERR_RUNTIME && contains(e.error(), "host says no"));
    CHECK(e.run("local t = nil; return t.x") == RL_ERR_RUNTIME && contains(e.error(), "nil"));
    CHECK(e.run("return 1") == RL_OK && e.error().empty());

    Engine raw(0, false);
    CHECK(raw.vm != nullptr);
    CHECK(api.run(raw.vm, "=raw", "return 1", 8, 0) == RL_ERR_USAGE);
    CHECK(api.reg(raw.vm, "print.x", 9) == RL_ERR_USAGE);
    CHECK(api.reg(raw.vm, "rusty.extra.fn", 9) == RL_OK);
    CHECK(api.seal(raw.vm) == RL_OK);
    CHECK(api.seal(raw.vm) == RL_ERR_USAGE);
    CHECK(api.reg(raw.vm, "rusty.late", 9) == RL_ERR_USAGE);
}

void test_sandbox()
{
    std::printf("sandbox\n");
    Engine e;
    CHECK(e.run("print(type(os), type(io), type(debug), type(loadstring), type(load))") == RL_OK);
    CHECK(e.take_prints() == "nil\tnil\tnil\tnil\tnil\n");
    CHECK(e.run("_G.evil = 1") == RL_ERR_RUNTIME && contains(e.error(), "readonly"));
    CHECK(e.run("rawset(_G, 'evil', 1)") == RL_ERR_RUNTIME && contains(e.error(), "readonly"));
    CHECK(e.run("string.rep = nil") == RL_ERR_RUNTIME && contains(e.error(), "readonly"));
    CHECK(e.run("rusty.add = nil") == RL_ERR_RUNTIME && contains(e.error(), "readonly"));
    CHECK(e.run("util.clamp = nil") == RL_ERR_RUNTIME && contains(e.error(), "readonly"));

    // Writes to plain globals stay in this mod's own environment.
    CHECK(e.run("counter = 5") == RL_OK);
    CHECK(e.run("print(counter)") == RL_OK && e.take_prints() == "5\n");
    Engine other;
    CHECK(other.run("print(tostring(counter), util ~= nil)") == RL_OK);
    CHECK(other.take_prints() == "nil\ttrue\n");
}

void test_memory_cap()
{
    std::printf("memory cap\n");
    const size_t cap = size_t(2) << 20;
    Engine e(cap);
    CHECK(e.ok);
    CHECK(api.memory_used(e.vm) < cap);
    CHECK(e.run("local t = {} for i = 1, 1000000 do t[i] = string.rep('x', 100) .. i end") == RL_ERR_MEMORY);
    CHECK(contains(e.error(), "not enough memory"));
    CHECK(api.memory_used(e.vm) <= cap);
    api.collect(e.vm);
    CHECK(e.run("print('alive')") == RL_OK && e.take_prints() == "alive\n");
}

void test_budget()
{
    std::printf("time budget\n");
    Engine e;
    auto t0 = std::chrono::steady_clock::now();
    int rc = e.run("while true do end", 100);
    double ms = elapsed_ms(t0);
    std::printf("  infinite loop aborted after %.1f ms (budget 100 ms)\n", ms);
    CHECK(rc == RL_ERR_BUDGET);
    CHECK(contains(e.error(), "budget"));
    CHECK(ms < 500.0);

    CHECK(e.run("print('still alive')") == RL_OK && e.take_prints() == "still alive\n");

    // A loop that keeps catching its own abort must still stop.
    t0 = std::chrono::steady_clock::now();
    rc = e.run("while true do pcall(function() while true do end end) end", 100);
    ms = elapsed_ms(t0);
    std::printf("  pcall-wrapped loop aborted after %.1f ms\n", ms);
    CHECK(rc == RL_ERR_BUDGET);
    CHECK(ms < 500.0);

    CHECK(e.run("local n = 0 for i = 1, 1000000 do n = n + i end print(n)", 5000) == RL_OK);
    CHECK(e.take_prints() == "500000500000\n");

    Engine f;
    CHECK(f.run("rusty.on('spin', function() while true do end end)") == RL_OK);
    std::vector<uint8_t> res;
    t0 = std::chrono::steady_clock::now();
    rc = call(f, f.host.handles["spin"], no_args(), res, 100);
    ms = elapsed_ms(t0);
    std::printf("  spinning handle aborted after %.1f ms\n", ms);
    CHECK(rc == RL_ERR_BUDGET);
    CHECK(ms < 500.0);
}

void test_require()
{
    std::printf("require\n");
    Engine e;
    CHECK(e.run("local lib = require('lib')\nprint(lib.value, require('lib') == lib)") == RL_OK);
    CHECK(e.take_prints() == "42\ttrue\n");
    CHECK(e.run("require('missing')") == RL_ERR_RUNTIME && contains(e.error(), "no such module"));
    CHECK(e.run("require('bad')") == RL_ERR_RUNTIME && contains(e.error(), "require 'bad'"));
    CHECK(e.run("require('loop')") == RL_ERR_RUNTIME && contains(e.error(), "circular"));
}

void test_util_and_names()
{
    std::printf("util helpers\n");
    Engine e;
    CHECK(e.run("print(util.trim('  a b  ') .. '|', util.clamp(15, 0, 10), #util.split('a,b,c', ','),"
                " util.split('x--y', '--')[2])") == RL_OK);
    CHECK(e.take_prints() == "a b|\t10\t3\ty\n");
    CHECK(e.run("util.split('a', '')") == RL_ERR_RUNTIME && contains(e.error(), "empty separator"));
}

void test_isolation_and_collect()
{
    std::printf("isolation\n");
    Engine a;
    Engine b;
    CHECK(a.run("shared_flag = 1") == RL_OK);
    CHECK(b.run("print(tostring(shared_flag))") == RL_OK && b.take_prints() == "nil\n");
    CHECK(a.run("local t = {} for i = 1, 20000 do t[i] = i end t = nil") == RL_OK);
    size_t before = api.memory_used(a.vm);
    api.collect(a.vm);
    CHECK(api.memory_used(a.vm) <= before);
}

} // namespace

int main(int argc, char** argv)
{
    const char* dll = argc > 1 ? argv[1] : "rusty-luau.dll";
    if (!load_api(dll))
        return 2;
    std::printf("rusty-luau ABI %u, Luau %s\n", api.abi_version(), api.luau_version());
    test_abi();
    test_run_and_host_functions();
    test_tables_across_the_boundary();
    test_call_lua_function();
    test_errors();
    test_sandbox();
    test_memory_cap();
    test_budget();
    test_require();
    test_util_and_names();
    test_isolation_and_collect();
    std::printf("luau engine: %d checks passed, %d failed\n", g_pass, g_fail);
    return g_fail ? 1 : 0;
}
