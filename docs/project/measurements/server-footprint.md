# Server footprint: idle memory, binary sizes, time to /healthz

Measured reports for `poph serve` idle memory, with and without the search (embedding) model, the
release binary sizes, and the time from process start to the first answer on `/healthz`. Every number
here comes from one command in this repository:

```bash
bash scripts/measure-server.sh                 # builds the release binaries first when missing
bash scripts/measure-server.sh --output FILE  # also appends the report block to FILE
export CARGO_TARGET_DIR=$HOME/.cache/pa-build/<worktree>   # optional: keep target/ out of the checkout
```

Options: `--bin PATH` (binary under test), `--port N` (default: a free port picked at run time),
`--samples N` (default 10), `--interval S` (default 1), `--skip-model` (without-model case only).
`CARGO_TARGET_DIR` is respected, as in `scripts/build-dist.sh`. The script needs `cargo`, `curl`,
`python3`, `ss`, `awk` and `sha256sum`, and network access when the model is not yet installed in the
measurement folder (`poph model install` downloads it and verifies the pinned sha256). It prints no
secret: the cipher key and the one-shot admin token it generates stay in the environment and in the
temporary folder, which is deleted at the end.

## Method

Each case runs the release `poph` binary against a fresh, empty data folder on `127.0.0.1`:

1. **Time to `/healthz`**: wall clock from process start until `GET /healthz` first answers 200
   (polled every 100 ms).
2. **Idle RSS**: `VmRSS` from `/proc/<pid>/status` sampled 10 times, 1 s apart, after the server is
   up; the table shows the median. The peak is `VmHWM` read at the end.
3. **Without the search model**: no `data/models` folder; the server starts and warns that search is
   off.
4. **With the search model**: `poph model install` puts the embedding model in the data folder, then
   the script creates one org, one agent, one knowledge group and one item through the admin API
   (`POST /admin/v1/orgs`, `.../agents`, `.../knowledge`, `.../items`) and links the group to the
   agent (`POST .../agents/<id>/knowledge/<group_id>`). Linking synchronises the index, which loads
   the ONNX session inside the server process; the script waits for the `embedding model loaded` log
   line and records its `seconds=` and `model_memory_mb=` (the load delta measured by the server
   itself). Idle RSS is sampled after that.
5. **Binary sizes**: byte size and sha256 of `poph` and `poph-extractor` next to it.

The model loads lazily in the server (first embedding call), so "with the model" always means after
the load above, not right after boot. The peak (`VmHWM`) covers the load itself; the median is the
idle state afterwards.

## Measurement: 2026-12-24, commit f08717dc

Binary built from `f08717dc40919c2dafecf919fa60db7c89b8011a` with
`cargo build --release --locked -p poph -p poph-files --bins`
(`CARGO_TARGET_DIR=$HOME/.cache/pa-build/lhn-03`). Machine: Fedora, Linux 7.3.8-200.fc44.x86_64,
AMD Ryzen 5 5600GT, 12 cores, 32,712,308 kB RAM. Toolchain: `rustc 1.100.0 (0ef1bc386 2026-11-09)`.
Script version: `2a4405c6` (the script does not change the binary). Two consecutive runs:

| Case | Time to /healthz | Idle RSS (median) | Idle RSS (peak, VmHWM) | Model load |
|---|---|---|---|---|
| Server without the search model (run 1) | 697 ms | 49,752 kB (~48.6 MiB) | 49,752 kB | not installed |
| Server without the search model (run 2) | 180 ms | 50,880 kB (~49.7 MiB) | 50,880 kB | not installed |
| Server with the search model loaded (run 1) | 143 ms | 414,224 kB (~404.5 MiB) | 583,844 kB (~570.2 MiB) | 1.36 s, +425 MB RSS |
| Server with the search model loaded (run 2) | 133 ms | 415,772 kB (~406.0 MiB) | 585,784 kB (~572.1 MiB) | 0.81 s, +425 MB RSS |

Binary sizes in both runs:

| Binary | Bytes | MiB | sha256 |
|---|---|---|---|
| `poph` | 64,958,720 | 61.9 | `d2f69092facbf319356060c35908de5ec41b3117f854cf8134b2512e55680796` |
| `poph-extractor` | 4,263,024 | 4.1 | `bc29d5e9710cc316bda89eeaf61781fdbb72d479eb57878b22c74071730586aa` |

Reading the table:

- The without-model idle RSS is stable across runs and across restarts of the same data folder
  (49,752–50,880 kB here; a same-folder restart during this measurement read 50,188 and 50,364 kB).
  The first run's longer time to `/healthz` (697 ms) is the one-time database creation; later starts
  answer in ~130–180 ms.
- Loading the search model adds ~364 MB to the idle median. The server-reported load delta is
  +425 MB; part of the load peak is released before the idle sampling, so the median delta is
  smaller than the load delta. The load peak is ~571 MiB.
- The two figures belong together: publishing the without-model number alone understates a server
  that actually searches.

## Divergence from the older ~20 MB figure

`docs/project/measurements/matrix-memory.md` measured ~20.4 MB idle RSS (Matrix off) around commit
`fec1f35f` (2026-12-11) with `scripts/measure-memory.sh` against a seeded database. At `f08717dc`
the same idle state measures ~50 MB with `scripts/measure-server.sh` against a fresh database, and
the seeded-versus-fresh difference does not explain it (restarts on the same folder stay at ~50 MB).
The README "~20 MB RSS" row is therefore stale at this commit; the claims table for the launch
records it as "keep only with the new measured value". Re-running
`bash scripts/measure-memory.sh --mode off --rooms 1 --messages 1` on a current binary is the way to
check whether the seeded method reads differently.

Related: [Matrix memory](matrix-memory.md) (module cost and throughput, `scripts/measure-memory.sh`)
and [Memory and concurrency](../../concepts/memory-and-concurrency.md).
