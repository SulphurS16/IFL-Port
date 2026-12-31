r"""The download for players, put together and looked through: local/package/IFL-Port-<version>/ and the same as a zip, with its SHA-256.

  python tools/package.py [--no-build] [--profile dist|release] [--without-counts]

The game's program is built by what it does most, once that was counted (`local/pgo/merged.profdata`), and is refused if those counts are another version's:

  python tools/package.py --count       the program with counters in it, in a test run; every run of it that ends in order (a tour, `--prepare`) leaves its counts in local/pgo/raw
  python tools/package.py --counted     puts those together for the next build (llvm-profdata of Rust's own version, from the folder of tools: PORT_TOOLS)

Only what is listed here goes in: launcher, game, SDL, FFmpeg's decoder, AMD's and Intel's upscalers with their licences, README.txt, licences (the port's own, the GPL and the permission added to it, first), and the list of all that (files.txt, by which
the launcher updates and removes the port). Nothing of the game, no keys, nothing of this PC; NVIDIA's DLSS isn't in it (the launcher fetches it from NVIDIA). It is refused when a program
holds a path of this PC or its user's name, needs a library that isn't Windows' own or in the download, or when anything else lies in the folder. With the author's signing key there
(`tools/key.sh`) the zip is signed for the launcher's updates. Nothing is published: a release is prepared in the release folder and only when the author asks for it.

Built with Cargo's `dist` profile (one piece; it takes a while). Beside it `<name>-debug` keeps what turns the addresses of a player's report into places in the code
(`tools/symbols.py`). (After another port of the author's, `tools/build/package.py`.)"""
import glob, hashlib, os, re, shutil, struct, subprocess, sys, textwrap, tomllib, zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, 'local', 'package')
HOST = 'x86_64-pc-windows-msvc'
TARGET = os.path.join(ROOT, 'local', 'target-package')
PGO = os.path.join(ROOT, 'local', 'pgo')
COUNTS = os.path.join(PGO, 'merged.profdata')
UPSCALERS = {
    'amd_fidelityfx_loader_vk.dll': '38a56a01fb3565c0757d9f5c1e4e69de4b65e5f2e5769b323b200dc1f142bab9',
    'amd_fidelityfx_upscaler_vk.dll': '4a7e895af6e0b615d40a84d59eb8c2b1054ad91cdd0c739567940270d51bdab7',
    'libxess.dll': '251659dd84a3e84de67c886a4186e01f3eca49b00641906fe38bb6b807e5d5b7',
    'LICENSE-FidelityFX.md': None, 'LICENSE-XeSS.txt': None, 'THIRD-PARTY-XeSS.txt': None}
PROGRAMS = ('ifl.exe', 'ifl-launcher.exe')
GIT = next((g for g in (r'C:\Program Files\Git\cmd\git.exe',) if os.path.exists(g)), 'git')
# Windows' own libraries (and what the makers' upscalers alone may need: the Visual C++ runtime, and Vulkan's loader from the graphics driver, without which there is no picture to begin with).
SYSTEM = re.compile(r'^(api-ms-win-.*|ext-ms-.*|kernel32|kernelbase|ntdll|user32|gdi32|advapi32|ole32|oleaut32|shell32|shlwapi|setupapi|cfgmgr32|hid|imm32|winmm|psapi|pdh|dbghelp|bcrypt|bcryptprimitives|'
                    r'ws2_32|version|wevtapi|winhttp|dwmapi|uxtheme|propsys|mf.*|avrt|dxgi|d3d12|powrprof|userenv|crypt32|combase|rpcrt4|secur32|synchronization)\.dll$', re.I)
RUNTIME = re.compile(r'^(msvcp140.*|vcruntime140.*)\.dll$', re.I)

TESTED = """On one PC only, with Windows 11, an AMD Ryzen 9 5900X, 32 GB of memory and an
NVIDIA GeForce RTX 4090, by scripts that play the game and look at its pictures.
Nobody has tried it yet on AMD's or Intel's graphics cards, on small ones, on
HDR displays, with real controllers, or from the game's start to its end."""


def stop(why):
    sys.exit('not packaged: ' + why)


def build(profile, count=False, counts=None):
    """Both programs: where each is. The launcher is made for any processor, so that it can say what one lacks; the game's program for those the game itself runs on (`.cargo/config.toml`)."""
    home = os.path.expanduser('~')
    cargo = os.environ.setdefault('CARGO_HOME', os.path.join(ROOT, 'local', 'cargo-home'))
    sysroot = subprocess.run(['rustc', '--print', 'sysroot'], capture_output=True, text=True, check=True).stdout.strip()
    # (Where this PC keeps the sources must not be in the programs: neither our own paths nor the crates' nor Rust's.)
    flags = [f'--remap-path-prefix={a}={b}' for a, b in ((ROOT, 'ifl'), (os.path.abspath(cargo), 'cargo'), (sysroot, 'rust'), (home, 'home'))]
    flags += ['-C', 'target-feature=+crt-static', '-C', 'link-arg=/PDBALTPATH:%_PDB%']
    config = tomllib.load(open(os.path.join(ROOT, '.cargo', 'config.toml'), 'rb'))
    any_, its = config['build']['rustflags'], config['target']['cfg(target_arch = "x86_64")']['rustflags']
    if count: its = its + ['-Cprofile-generate=' + os.path.join(PGO, 'raw'), '--cfg', 'ifl_counted']
    if counts: its = its + ['-Cprofile-use=' + counts]
    made = {}
    for what, own, where in (('ifl', its, TARGET + ('-counted' if count else '')),) + ((('ifl-launcher', any_, TARGET + '-launcher'),) if not count else ()):
        env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS='\x1f'.join(flags + own))
        subprocess.run(['cargo', 'build', '--locked', '--offline', '--profile', profile, '--target', HOST, '--target-dir', where, '-p', what], cwd=ROOT, env=env, check=True)
        made[what] = os.path.join(where, HOST, profile)
    return made


def unit(profile, count=False):
    """What Cargo calls the game's program: its functions' names go by it, and counts hold for no others. (It changes with the version.)"""
    l = glob.glob(os.path.join(TARGET + ('-counted' if count else ''), HOST, profile, '.fingerprint', 'ifl-*', 'bin-ifl'))
    return os.path.basename(os.path.dirname(max(l, key=os.path.getmtime))) if l else ''


def count(profile):
    d = build(profile, count=True)['ifl']
    to = os.path.join(ROOT, 'local', 'run', 'counted')
    os.makedirs(to, exist_ok=True)
    shutil.rmtree(os.path.join(PGO, 'raw'), ignore_errors=True)
    for f in (os.path.join(d, 'ifl.exe'), os.path.join(d, 'ifl.pdb'), os.path.join(ROOT, 'local', 'sdl', 'windows', 'SDL3.dll'), os.path.join(ROOT, 'local', 'video', 'windows', 'video.dll')): shutil.copy2(f, to)
    print('a test run made')


def counted(profile):
    tools = os.environ.get('PORT_TOOLS', os.path.join(os.path.dirname(ROOT), 'Tools', 'tools'))
    tool = glob.glob(os.path.join(tools, 'llvm-tools-*', '**', 'llvm-profdata.exe'), recursive=True)
    raw = glob.glob(os.path.join(PGO, 'raw', '*.profraw'))
    if not tool or not raw: stop('no llvm-profdata' if not tool else 'nothing was counted')
    subprocess.run([tool[0], 'merge', '-o', COUNTS, *raw], check=True)
    open(COUNTS + '.unit', 'w').write(unit(profile, True))
    print(f'{len(raw)} runs counted: {COUNTS}, {os.path.getsize(COUNTS) / 1e6:.1f} MB')


def permission():
    """The port's own license as the download has it beside the GPL's text: what the page `docs/license.md` says, as plain text."""
    page = next((p for p in (os.path.join(ROOT, 'release', 'docs', 'license.md'), os.path.join(ROOT, 'docs', 'license.md')) if os.path.isfile(p)), None) or stop('license.md is missing')
    t = open(page, encoding='utf-8').read().replace('\r\n', '\n').replace('[LICENSE](../LICENSE)', 'LICENSE.txt')
    out = []
    for p in re.split(r'\n{2,}', t.strip()):
        if p.startswith('[Back to'): continue
        head = re.match(r'(#+) (.+)$', p)
        p = head[2] if head else textwrap.fill(re.sub(r'\[([^\]]+)\]\([^)]*\)', r'\1', p).replace('`', ''), 78)
        out.append(p + ('\n' + '=-'[len(head[1]) > 1] * len(p) if head else ''))
    return '\n\n'.join(out) + '\n'


def imports(path):
    """The libraries a program names (its import table and the one for later)."""
    b = open(path, 'rb').read()
    pe = struct.unpack_from('<I', b, 60)[0]
    n, opt = struct.unpack_from('<H', b, pe + 6)[0], pe + 24
    dirs = opt + 112
    sec = opt + struct.unpack_from('<H', b, pe + 20)[0]
    parts = [struct.unpack_from('<IIII', b, sec + 40 * k + 8) for k in range(n)]
    at = lambda rva: next((rva - v + raw for size, v, rs, raw in parts if v <= rva < v + max(size, rs)), None)
    text = lambda o: b[o:b.index(b'\0', o)].decode('latin1')
    out = []
    for d, step, name in ((1, 20, 12), (13, 32, 4)):
        rva = struct.unpack_from('<I', b, dirs + 8 * d)[0]
        o = at(rva) if rva else None
        while o:
            r = struct.unpack_from('<I', b, o + name)[0]
            if not r: break
            out.append(text(at(r))); o += step
    return out


def main(a):
    profile, make, do, counts = 'dist', True, None, COUNTS if os.path.isfile(COUNTS) else None
    while a:
        k = a.pop(0)
        if k == '--no-build': make = False
        elif k == '--profile': profile = a.pop(0)
        elif k in ('--count', '--counted'): do = count if k == '--count' else counted
        elif k == '--without-counts': counts = None
        else: sys.exit(__doc__)
    if do: return do(profile)
    version = re.search(r'^version = "(.+)"', open(os.path.join(ROOT, 'Cargo.toml'), encoding='utf-8').read(), re.M)[1]
    if make: build(profile, counts=counts)
    if counts and open(counts + '.unit').read() != unit(profile): stop('the counts are of another version: tools/package.py --count, runs with it, --counted (or --without-counts)')
    made = {'ifl.exe': os.path.join(TARGET, HOST, profile), 'ifl-launcher.exe': os.path.join(TARGET + '-launcher', HOST, profile)}
    name = f'IFL-Port-{version}'
    d = os.path.join(OUT, name)
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(os.path.join(d, 'upscalers')); os.makedirs(os.path.join(d, 'licenses'))
    put = lambda src, to: shutil.copy2(src, os.path.join(d, to)) if os.path.isfile(src) else stop(f'{src} is missing')
    for f in PROGRAMS: put(os.path.join(made[f], f), f)
    put(os.path.join(ROOT, 'local', 'sdl', 'windows', 'SDL3.dll'), 'SDL3.dll')
    put(os.path.join(ROOT, 'local', 'video', 'windows', 'video.dll'), 'video.dll')
    for f, sha in UPSCALERS.items():
        src = os.path.join(ROOT, 'local', 'upscalers', f)
        if sha and hashlib.sha256(open(src, 'rb').read()).hexdigest() != sha: stop(f'{f} is not the recorded version (docs/PROVENANCE.md)')
        put(src, f'upscalers/{f}')
    # Licences: the port's own, and those of all it is built with.
    put(os.path.join(ROOT, 'LICENSE'), 'licenses/LICENSE.txt')
    open(os.path.join(d, 'licenses', 'LICENSE-PERMISSION.txt'), 'w', encoding='utf-8', newline='\n').write(permission())
    put(os.path.join(ROOT, 'THIRD_PARTY.md'), 'licenses/THIRD_PARTY.md')
    put(os.path.join(ROOT, 'assets', 'fonts', 'Inter-LICENSE.txt'), 'licenses/Inter.txt')
    for f, to in (('sdl.txt', 'SDL3.txt'), ('hidapi.txt', 'hidapi.txt'), ('ffmpeg-LGPL-2.1.txt', 'FFmpeg-LGPL-2.1.txt'), ('mingw-w64-runtime.txt', 'MinGW-w64.txt'), ('libatrac9.txt', 'LibAtrac9.txt')): put(os.path.join(ROOT, 'licenses', f), f'licenses/{to}')
    subprocess.run([sys.executable, '-I', os.path.join(ROOT, 'tools', 'notices.py'), os.path.join(d, 'licenses', 'NOTICES.txt')], cwd=ROOT, check=True)
    t = open(os.path.join(ROOT, 'docs', 'PLAYER_README.txt'), encoding='utf-8').read().replace('@VERSION@', version).replace('@TESTED@', TESTED)
    open(os.path.join(d, 'README.txt'), 'w', encoding='utf-8', newline='\r\n').write(t)
    files = lambda: sorted(os.path.relpath(os.path.join(b, f), d).replace('\\', '/') for b, _, l in os.walk(d) for f in l)
    listed = sorted([*files(), 'files.txt'])
    open(os.path.join(d, 'files.txt'), 'w', encoding='utf-8', newline='\n').write(''.join(f'{f}\n' for f in listed))

    # Looked through.
    home, user = os.path.expanduser('~'), os.environ.get('USERNAME', '')
    needles = [ROOT, ROOT.replace('\\', '/'), home, home.replace('\\', '/'), 'the ports' folder', 'the ports' folder'] + ([f'\\{user}\\', f'/{user}/'] if len(user) >= 4 else [])
    for f in PROGRAMS + ('SDL3.dll', 'video.dll'):
        b = open(os.path.join(d, f), 'rb').read()
        low, wide = b.lower(), b.decode('utf-16-le', 'ignore').lower() + b[1:].decode('utf-16-le', 'ignore').lower()
        for n in needles:
            if n.lower().encode() in low or n.lower() in wide: stop(f'{f} holds a path of this PC')
    there = {f.lower() for _, _, l in os.walk(d) for f in l}
    for base, _, l in os.walk(d):
        for f in l:
            if f.lower().endswith(('.exe', '.dll')):
                for i in imports(os.path.join(base, f)):
                    if not (SYSTEM.match(i) or i.lower() in there or ('upscalers' in base and (RUNTIME.match(i) or i.lower() == 'vulkan-1.dll'))): stop(f'{f} needs {i}, which Windows does not bring')
    if any('nvngx' in f or f.endswith(('.pkg', '.psarc', '.prx', '.sprx', '.trp', '.key')) for f in there): stop('something is in it that must not be')
    z = os.path.join(OUT, name + '.zip')
    with zipfile.ZipFile(z, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as out:
        for f in files(): out.write(os.path.join(d, f), f)
    sha = hashlib.sha256(open(z, 'rb').read()).hexdigest()
    open(z + '.sha256', 'w', newline='\n').write(f'{sha}  {name}.zip\n')
    # (Which commit it is of, for `tools/release/release.py`: none where the sources hold something that isn't committed.)
    git = lambda *a: subprocess.run([GIT, '--no-optional-locks', *a], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    changed = git('status', '--short', '--untracked-files=no', '--', 'crates', 'assets', 'res', 'licenses', 'docs/PLAYER_README.txt', 'Cargo.toml', 'Cargo.lock', 'THIRD_PARTY.md', 'LICENSE', 'release/docs/license.md', 'tools/package.py', 'tools/notices.py')
    open(z + '.commit', 'w', newline='\n').write(('changed since ' if changed else '') + git('rev-parse', 'HEAD') + '\n')
    if changed: print('not committed yet:\n' + changed)
    # (Signed with the author's key, which lies outside Git: the launcher takes no other update.)
    key = os.path.join(ROOT, 'local', 'keys', 'update-signing-key.pem')
    if os.path.isfile(key):
        subprocess.run(['openssl', 'pkeyutl', '-sign', '-inkey', key, '-rawin', '-in', z, '-out', z + '.sig'], check=True)
    for f in files(): print(f'{os.path.getsize(os.path.join(d, f)):>12,}  {f}')
    print(f'{z}: {os.path.getsize(z) / 1e6:.1f} MB, SHA-256 {sha}{"" if os.path.isfile(key) else ", not signed (no key yet: tools/key.sh)"}')
    # (What reads the addresses in a player's report: stays here.)
    keep = os.path.join(OUT, name + '-debug')
    os.makedirs(keep, exist_ok=True)
    for f, of in (('ifl.pdb', 'ifl.exe'), ('ifl_launcher.pdb', 'ifl-launcher.exe')):
        if os.path.isfile(os.path.join(made[of], f)): shutil.copy2(os.path.join(made[of], f), os.path.join(keep, f))


if __name__ == '__main__':
    main(sys.argv[1:])
