# /// script
# requires-python = ">=3.11"
# dependencies = ["click>=8.1"]
# ///
"""What a cold start of the codecite binary reads, per release profile (#353).

The page cache can't be dropped without root, but one file's pages can:
posix_fadvise(DONTNEED) evicts the binary, so the next run pages it in from
disk as a cold start does. Everything else (libc, the corpus, the checkout)
stays cached, so this isolates the binary's own share of a cold start.

    uv run experiments/cold-start/cold_start.py compare BIN... [--runs N] [--arg def --arg Store]
    uv run experiments/cold-start/cold_start.py pages BIN [--arg def --arg Store]

`compare` runs the binaries interleaved, binary-cold then warm, and reports
the p50 wall time, the major and minor faults, and how much of the binary
was read from disk. `pages` runs one binary-cold call and splits the pages
it read by ELF section. Run both from inside an indexed checkout.
"""

import ctypes
import mmap
import os
import statistics
import subprocess
import time

import click

PAGE = 4096


def evict(path: str) -> None:
    """Drops `path`'s pages from the page cache."""
    fd = os.open(path, os.O_RDONLY)
    try:
        os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
    finally:
        os.close(fd)


def resident(path: str) -> list[bool]:
    """Which of `path`'s pages are in the page cache (mincore)."""
    size = os.path.getsize(path)
    pages = (size + PAGE - 1) // PAGE
    libc = ctypes.CDLL(None, use_errno=True)
    libc.mmap.restype = ctypes.c_void_p
    libc.mmap.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_long]
    libc.munmap.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
    fd = os.open(path, os.O_RDONLY)
    try:
        addr = libc.mmap(None, size, mmap.PROT_READ, mmap.MAP_SHARED, fd, 0)
        if addr in (None, ctypes.c_void_p(-1).value):
            raise OSError(ctypes.get_errno(), "mmap failed")
        try:
            vec = (ctypes.c_ubyte * pages)()
            if libc.mincore(ctypes.c_void_p(addr), ctypes.c_size_t(size), vec) != 0:
                raise OSError(ctypes.get_errno(), "mincore failed")
            return [bool(vec[i] & 1) for i in range(pages)]
        finally:
            libc.munmap(addr, size)
    finally:
        os.close(fd)


def run(binary: str, args: tuple[str, ...]) -> tuple[float, os.struct_rusage | None]:
    """Runs `binary args` once; its wall milliseconds and resource usage."""
    start = time.perf_counter()
    proc = subprocess.Popen([binary, *args], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    _, status, usage = os.wait4(proc.pid, 0)
    elapsed = (time.perf_counter() - start) * 1000
    if os.waitstatus_to_exitcode(status) != 0:
        raise click.ClickException(f"{binary} {' '.join(args)} failed")
    return elapsed, usage


@click.group()
def cli() -> None:
    """Measure a binary-cold start."""


@cli.command()
@click.argument("binaries", nargs=-1, required=True)
@click.option("--runs", default=100, show_default=True, help="Rounds over all binaries.")
@click.option("--arg", "args", multiple=True, default=("def", "Store"), show_default=True,
              help="An argument to pass, repeatable.")
def compare(binaries: tuple[str, ...], runs: int, args: tuple[str, ...]) -> None:
    """Binary-cold and warm runs of BINARIES, interleaved."""
    rows = {b: {k: [] for k in ("cold", "warm", "read", "majflt", "minflt", "cpu")} for b in binaries}
    for b in binaries:
        for _ in range(5):
            run(b, args)
    for i in range(runs):
        for b in binaries if i % 2 == 0 else binaries[::-1]:
            evict(b)
            t, usage = run(b, args)
            rows[b]["cold"].append(t)
            rows[b]["majflt"].append(usage.ru_majflt)
            rows[b]["read"].append(sum(resident(b)) * PAGE)
            t, usage = run(b, args)
            rows[b]["warm"].append(t)
            rows[b]["minflt"].append(usage.ru_minflt)
            rows[b]["cpu"].append((usage.ru_utime + usage.ru_stime) * 1000)
    med = statistics.median
    click.echo(f"args: {' '.join(args)}  runs: {runs}  load: {os.getloadavg()[0]:.1f}")
    for b, r in rows.items():
        click.echo(
            f"{os.path.basename(b):20} size {os.path.getsize(b) / 1e6:6.2f} MB"
            f" | binary-cold p50 {med(r['cold']):6.2f} ms, read {med(r['read']) / 1e6:5.2f} MB,"
            f" majflt {med(r['majflt']):3.0f}"
            f" | warm p50 {med(r['warm']):6.2f} ms, cpu {med(r['cpu']):6.2f} ms, minflt {med(r['minflt']):4.0f}"
        )


@cli.command()
@click.argument("binary")
@click.option("--arg", "args", multiple=True, default=("def", "Store"), show_default=True,
              help="An argument to pass, repeatable.")
def pages(binary: str, args: tuple[str, ...]) -> None:
    """The pages one binary-cold run of BINARY reads, by ELF section."""
    evict(binary)
    run(binary, args)
    res = resident(binary)
    click.echo(f"read {sum(res) * PAGE / 1e6:.2f} MB of {os.path.getsize(binary) / 1e6:.2f} MB")
    out = subprocess.run(["readelf", "-SW", binary], capture_output=True, text=True, check=True).stdout
    for line in out.splitlines():
        fields = line.replace("[ ", "[").split()
        if len(fields) < 7 or not fields[0].startswith("[") or not fields[1].startswith("."):
            continue
        name, kind, offset, size = fields[1], fields[2], int(fields[4], 16), int(fields[5], 16)
        if kind == "NOBITS" or size == 0:
            continue
        first, last = offset // PAGE, (offset + size - 1) // PAGE
        hit = sum(res[first:last + 1])
        if hit:
            click.echo(f"  {name:20} {size / 1e6:6.2f} MB  read {hit * PAGE / 1e6:5.2f} MB ({100 * hit / (last - first + 1):.0f}%)")


if __name__ == "__main__":
    cli()
