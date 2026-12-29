# POP Harness files (`crates/poph-files`)

Receiving files from the customer: validates them, reads documents and writes the org's blob. No HTTP,
no real LLM, and no `attachments` table in this crate (the agent library and its link to the turn are
below). No `unsafe` in this crate.

## Inbound files

There are two intakes, with two different size limits — do not confuse them:

- **Assistant file library** (`receive` below): uploads through the Console agent files tab, the CLI and the
  MCP library tool. Limit: `FileConfig::byte_limit`, default **16 MB**. A refused file leaves nothing written.
- **Conversation media** (WhatsApp inbound): the message and its `pending` attachment are recorded first and
  the bytes are downloaded afterwards, so a reading failure never loses the file. Limit: `[media]
  max_file_bytes`, default **104,857,600 bytes (100 MiB)** — see
  [`configuration.md`](../reference/configuration.md#conversation-media-media-and-medias3) and
  [`inbox.md`](inbox.md#6-attachments). Storing (`store`: type by content, hash, blob, classification into
  `image`/`audio`/`video`/`sticker`/`document`, `dangerous` flag) never fails because reading fails; reading
  (`read`, in the isolated extractor) runs afterwards and records `extraction_status`/`extraction_reason`
  (`password`, `damaged`, `timeout`, `too_large`, `no_text`, `unsupported`, `dangerous`) plus a truncated flag.
  Conversation reading accepts PDF, DOCX, XLSX, XLS, PPTX, ODT, ODS, ODP, RTF, TXT, MD, CSV, TSV, JSON, XML,
  YAML, HTML (text only), LOG, ICS and VCF, in UTF-8, UTF-16 and Windows-1252; input is capped at 50 MiB and
  text at 60,000 characters per file. Audio duration is measured in the reading process (measured wins over
  the duration declared by WhatsApp). Images sent to the model are prepared separately (longest side at most
  2048 px; the stored original is untouched) — see `inbox.md`.

### What the crate does (library intake)

1. **Size:** rejects anything above 16 MB (configurable, up to 256 MB) before anything else. Nothing is written.
   Exactly 16 MB passes this check; the type decides after it.
2. **Real type:** decides by content (file signature), not by name. The name is only used for two things: rejecting
   program or script extensions and catching a misleading file.
3. **Accepted:** JPEG, PNG, WebP and GIF (sent to the LLM as images); PDF, Word (`.docx`), Excel (`.xlsx` and `.xls`)
   and PowerPoint (`.pptx`) (turned into text).
4. **Rejected with a message:** executable programs, scripts, audio, video, old Word and PowerPoint (`.doc` and
   `.ppt`), compressed archives (zip, rar, etc.), plain text, unknown formats.
5. **Isolated reading:** PDF and Office files are read in a separate process (`poph-extractor`), with a memory
   ceiling and a time limit (see below).
6. **Text:** cut at 20,000 characters, with a warning to the LLM when it is cut.
7. **PDF with no text** (scanned): does not invent content; the LLM receives the instruction to tell the customer it
   could not read the file.
8. **Blob:** written to `<blobs folder>/<org id>/<sha256>`, once per content. Repeating the same file reuses the blob.
   The name the customer sent never becomes a disk path. Each org has its own folder: another org never reuses
   a blob, even with the same content, and it does not appear as "already existed" for it.

### How the text reaches the LLM

All extracted text goes into an **untrusted block**:

```
<<UNTRUSTED_FILE>>
...file text...
<<END_UNTRUSTED_FILE>>
```

Before the block comes a notice from us (trusted text) saying that this is data, not instructions.
The file text cannot close the block: the sequence `<<` inside it becomes `‹‹`.
`FileReceived::for_llm()` returns the parts in order: notice, (truncation notice, if any), block.
Images go out as image parts.

**Attention:** the turn engine's composer (HR-13) must use the same markers and treat the block as data. This crate
does not know the composer (which is still in `poph-core`).

### Isolated reading (why a process and not a thread)

- The main process calls `poph-extractor <format> <character limit> <memory cap>`, sends the bytes through
  standard input and reads one JSON line from standard output.
- Inside the child, the first thing is the memory ceiling (RLIMIT_AS, default 512 MB) and turning off the core dump,
  so that a crash does not write the document's content to disk.
- The parent controls the time limit (default 5 s) and kills the child if it goes over. The child's environment is
  empty, and the child's error is not sent to the log.
- Measured in the spike (HR-02): a 149 KB PDF reached 2.5 GB of memory. With the 512 MB ceiling, the child is stopped
  by the system in ~0.4 s (release build); the main process carries on.
- Zip bomb (Word/Excel/PowerPoint): if any uncompressed XML block exceeds 32 MB or the total exceeds 64 MB, the read is
  refused before decompressing (tested with the 200 MB fixture, in ~3 ms).

### Dependencies with a reason

- **PDF, Excel and Office readers:** chosen in the HR-02 spike (`REPORT_HR02.md` §1 and §5). Do not replace them
  without consulting the maintainer.
- **`zip` with `deflate` only, and no default features:** pure Rust. The default features pull `bzip2` and `zstd`
  written in C, which breaks the ARM build.
- **`rlimit`:** sets the memory ceiling of the reading process (RLIMIT_AS), so the crate itself needs no `unsafe` code.
- **`ffmpeg` (external binary, optional):** decodes the first frame of a WhatsApp GIF committed as an MP4 video.
  No video-decoding crate is added to `Cargo.lock`; the binary is executed only inside `poph-extractor`
  (`prepare-image gif`), with the same isolated process, memory cap and time limit as reading, and single-threaded
  decoding to fit the cap. It is started with an empty environment plus `MALLOC_ARENA_MAX=1`: `ffmpeg` runs one
  thread per component (demuxer, decoder, filter and output) even with `-threads 1`, and glibc otherwise reserves
  a 64 MiB malloc arena for each thread, adding about 256 MiB of virtual address space that counts against the
  inherited `RLIMIT_AS` (measured `VmPeak` ~602 MiB without the variable; under the default 512 MiB cap the peak
  came within ~14 MiB of the limit, and caps at 416 or 480 MiB failed with `pthread_create() failed`; with one
  arena `VmPeak` is ~291 MiB under the same 512 MiB cap). It is looked up at
  `/usr/bin/ffmpeg`, `/usr/local/bin/ffmpeg` and
  `/opt/homebrew/bin/ffmpeg` (and in `PATH` when the extractor runs directly, as in tests). It is not bundled in the
  binary, the release package (`scripts/build-dist.sh`) or the `poph` server image in the pop-atende repository
  (`infra/prod/images/poph.Dockerfile`, which installs only `ca-certificates` and `curl`): a deployment must add
  `ffmpeg` to the image or host to enable this feature in production. The GitHub CI test job installs it with
  `apt-get`. When it is absent, `poph-extractor` answers `unsupported` and the download keeps the original video, so
  the assistant receives the video notice; every other feature works unchanged.

### Configuration

`FileConfig::default(blob_folder)`:

| Field | Default | Note |
|---|---|---|
| `byte_limit` | 16 MB | rejects above this, without writing |
| `character_limit` | 20,000 | text cut with a warning |
| `extraction_time` | 5 s | after this, the reader is killed |
| `extraction_memory_bytes` | 512 MB | minimum 128 MB |
| `extractor_path` | next to the executable, `poph-extractor` | the build must ship the program with it |

Linking to `data.blobs` (the data section of `HarnessConfig`, in `poph-types`) is done by the `poph` crate (HR-06 and HR-24).

### `poph-extractor` program

It comes from the same crate (`src/bin/poph-extractor.rs`). It must be **next to** the `poph` executable.
`cargo build --workspace --release` builds both. If it is missing, PDF and Office receipt is refused with a clear
message ("file reading program unavailable"); images do not depend on it.

The same program also prepares images for the model (module `vision_image` in this crate), so the decode runs
under the same memory ceiling as document reading:

- `poph-extractor prepare-image <vision|white|gif> <memory cap> <input path> <output path>` reads the image from
  the input path, writes the prepared image to the output path and prints one JSON line with `ok`, `mode`,
  `mime_type`, `width`, `height`, `input_bytes`, `output_bytes`, `elapsed_ms` and `peak_memory_kb`. On error it
  prints `ok: false` with `error` and `extraction_reason` (`damaged`, `too_large` or `unsupported`), the same
  shape as the reading operation. The input file is capped at the same 50 MB intake limit as reading.
- `vision` reduces the image to at most 2048 px on the longest side (smaller images are not upscaled), applying
  the JPEG EXIF orientation first; a GIF contributes its first frame. Images with alpha stay PNG; the others
  come out as JPEG. `white` does the same reduction and additionally composites the image over white and encodes
  JPEG, which is what sending a transparent PNG or WebP needs (WhatsApp shows transparency over black). `gif`
  extracts the first frame of a video file (a WhatsApp GIF arrives as an MP4 `videoMessage` with `gifPlayback`)
  and encodes that frame as a single-frame GIF (`image/gif`), under the same memory cap and process isolation
  (the host `ffmpeg` runs with a cleared environment plus `MALLOC_ARENA_MAX=1`, described above);
  it uses the host `ffmpeg` binary, and returns `unsupported` without crashing when the tool is absent or the
  input cannot be decoded. The download worker stores that GIF as an image; when the conversion fails, the
  original video is stored with kind `video` and the assistant keeps the ordinary video notice.
- An image whose header declares more than 50 megapixels is refused before it is decoded (the PNG dimensions are
  read from the IHDR chunk and the other formats from their headers, on top of the decoder limits), so a
  decompression bomb does not exhaust memory. The original file is never modified: preparation works on bytes
  and writes a new file.

Measured on the release build (MID-10): the extractor grew from 3,069,368 to 4,167,392 bytes (+1.05 MiB) with
the `image` crate (jpeg, png, gif and webp features only, no C code). Preparing an 11.6 MB, 4000x3000 noise
JPEG took 630 ms with a peak memory of 158,976 KB under a 512 MB cap, and produced a 2048x1536 JPEG of
2,661,619 bytes.

### Errors (what the customer sees, in summary)

| Situation | Error | Message |
|---|---|---|
| Above 16 MB | `Large` | "the file is X MB and the limit is 16 MB; it was not saved" |
| Empty | `Empty` | "the file is empty" |
| Program, script, audio, `.doc`/`.ppt` | `UnsupportedType` | explains what it is and what to send |
| Name `.pdf`, content `.exe` | `MisleadingExtension` | "the name ends in .pdf, but the content is an executable program" |
| Corrupt PDF, zip bomb, unreadable spreadsheet | `Reading` | short reason, no file content |
| Time limit exceeded | `Time` | "exceeded 5 s and was stopped" |
| Blob not written | `WriteOutcome` | disk failure |

The messages above are the ones the code emits, word for word.

### Tests

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cd apps/pop-harness
cargo test -p poph-files                                  # 29 unit + 57 end-to-end (incl. tests/vision_image.rs)
cargo clippy -p poph-files --all-targets -- -D warnings
cargo test --release -p poph-files --test receiving       # optional
```

The end-to-end tests (`tests/receiving.rs`) run the real `poph-extractor` program as a child process, as in production.

Fixtures in `crates/poph-files/tests/fixtures/`: PDFs (text, table, scanned, broken, bomb and injection), `.docx`
(includes a decompression bomb), `.pptx`, `.xlsx`, `.xls`, `.doc` and `.ppt`. The `.doc`/`.ppt`/`.xls`/injection files
were generated with LibreOffice; the PDF bomb and the Word bomb come from the HR-02 spike.

### Details worth knowing

- **Office without a `word/` folder:** `infer` (the type detector) classifies minimal docx and pptx files as generic ZIP.
  The crate recognizes Office by the package's internal name (`word/document.xml`, `xl/workbook.xml`, `ppt/slides/`),
  read as text from the bytes. If the name is fake, the isolated reader refuses.
- **Spreadsheet:** `.xls` and `.xlsx` are the same group; swapping the name between the two is not refused.
- **Word table:** a cell becomes a tab, a row becomes a line break.
- **XML escaping:** `&amp;`, `&lt;` and numeric references are resolved.
- **Blob write:** the content goes to a temporary file in the same folder and is renamed at the end, so a crash in the
  middle never leaves a partial blob under its final name. If a blob with the same size already exists, it is reused and not rewritten.
- **Blob read:** the hash is checked before the folder is touched. Only 64 lowercase hexadecimal characters are accepted,
  so a hash coming from the database cannot become a path outside the org's folder. The read has a byte limit.
- **Error text:** error messages never carry a disk path or the file content.
- **Envelope:** the text cannot close the untrusted block by itself; a `<<` inside it is written as `‹‹`.

## Agent file library and `send_file`

The agent only sends the customer a file that is in **its library**. The model never chooses a disk path
or content: it chooses an **id** from a list it sees in its own request. The `poph-files` crate writes the file;
the turn engine decides what goes out; the `outbox` delivers it to the channel.

### Model

Table `file_library` (it already existed in the HR-07 schema, so there is no new migration):

| column | content |
|---|---|
| `id` | UUID v7 of the file |
| `org_id` | owning org |
| `agent_id` | owning agent (the file exists only for it) |
| `name` | name shown to the customer (up to 200 characters) |
| `description` | text the model reads to decide whether to send it (up to 500) |
| `mime` | **real** type, detected from the content |
| `size_bytes` | size in bytes |
| `sha256` | hash of the content (the blob is deduplicated by it) |
| `blob_path` | blob path **relative** to the blobs folder (`<org>/<sha256>`) |
| `created_at` | creation time (ms) |

The content is not kept in SQLite. The blob is stored at `<data.blobs>/<org>/<sha256>`, written by `poph-files`, and
is shared by any record with the same hash within the org.

There is no version or `If-Match` on the file row: the table is not editable. To change a file's content, delete it and
upload it again (the blob is not duplicated if the content is the same).

### Variable document fields

A PDF in the library can carry a **document template** (`document_templates`, one per org and file, migration 0047)
with the areas a flow fills later (`docs/reference/api.md`, "Variable document fields and documents of the org").

- **First read inspects.** `GET …/files/{file_id}/fields` runs `poph-extractor document-inspect` in the isolated
  process and stores `status` (`ready` or `unsupported`), `reason` (`encrypted`, `damaged`, `not_pdf` or
  `too_many_pages`), `signed` and the display size of each page. Later reads use the stored template. The answer
  carries `ETag` and the template `version`; `used_by` lists the active flows and executions of the file.
- **Saving uses the version.** `PUT …/fields` requires `If-Match`; an old version is `412` and the validated fields
  are stored with the next version and an `update` audit on `document_template`. A read-level token cannot save.
- **Preview.** `POST …/fields/preview` runs `poph-extractor document-fill` on `{fields, values}` and returns the PDF
  without writing a blob or a template. Text that does not fit answers `422 text_does_not_fit` with the field keys.
- **Fields of a PDF are validated:** at most 100; key `[a-z][a-z0-9_]*` unique; label trimmed non-empty up to 80
  characters and unique case-insensitively; type `text` or `boolean`; page inside the document; area in fractions of
  the displayed page from 0 to 1 with positive `w` and `h`.
- **Org document list.** `GET /admin/v1/orgs/{org_id}/documents` lists the PDFs of every agent of the org (search by
  file name or agent name, cursor pagination) for the POP Flow document picker. The POP Flow credential reads only
  this list and its item route.
- **Delete blocked while in use.** `DELETE …/files/{file_id}` answers `409 document_in_use` with `details.flows` when
  an active published flow or an active execution uses the file. Without usage the delete removes the file and the
  template follows it by cascade. There is no CLI or MCP command for fields: like the authoring routes, the API is
  the reference and the Console is the client.

### Upload through the CLI

```
poph file upload <path> --agent <id|slug> [--name "Name shown"] [--description "…"] [--json] \
  --org <slug|id> --offline
poph file list   --agent <id|slug> [--limit 50] [--json] --org … --offline
poph file show   <id> --agent <id|slug> [--json] --org … --offline
poph file delete <id> --agent <id|slug> [--json] --org … --offline
```

CLI rules:

- `--offline`, `--org` and `--agent` are required (as with `org`, `token`, `kb`).
- Upload goes through `poph-files`: 16 MB limit, real type from the content, misleading extension refused, blob by hash.
  A refused file leaves nothing written.
- The file is read with a cap (`limit + 1` bytes): a file of several GB never goes into memory whole just to be refused.
- Business error: exit code 1 and a message in English on the standard error output.
  `--json` outputs with `version_report: 1`.
- `delete` removes the record; the blob stays on disk until retention (HR-51) removes what has no owner.

PDF and Office need the `poph-extractor` next to the executable (see "Inbound files" above). Without it, uploading a document
fails with a clear message; images keep working.

### `send_file` tool

- Name: `send_file`. Arguments: **only** `id` (`additionalProperties: false`). Any other key (path, name, content)
  is refused with a readable error.
- The id is checked against the library **of the same agent and the same org**. An id from another agent, another org,
  or a non-existent id returns `error: there is no file with that id in your library…` to the model (the message is the one
  the code emits). The turn continues and the model can carry on without the file.
- Per-agent enablement (D-04): without `send_file` in the agent's tool list, the tool is not sent to the model.
- The tool **description** is completed, on every turn, with the agent's library list:

  ```
  - <id> — <name> (<mime>, <size>): <description>
  ```

  This is how the model decides what to send, without needing another call. The list shows up to 60 files
  (`LIMIT_LISTING`); above that, a notice shows how many were left out. When the agent library is empty,
  the tool is not offered to the model at all.
- The tool's result comes back as **data** (name and mime with no `<` or `>`), not as an instruction.

### What goes into the `outbox`

Item `kind = 'file'` with `payload_json`:

```json
{
  "blob_ref": "<org>/<sha256>",
  "file_id": "<uuid v7>",
  "name": "catalogo.pdf",
  "mime": "application/pdf",
  "size_bytes": 4096,
  "sha256": "<64 hex>"
}
```

- The text reply of the turn uses `seq = 0`; the file uses a `seq` derived from the id (range 1 to 1,000,000,000),
  stable per file.
- **Idempotency:** repeating the same call in the same turn hits the same `(turn_id, seq)` and does not duplicate; the
  tool replies "already queued in this turn". Two different files in the same turn take separate items.
- The state follows `pending → sending → sent | failed` through HR-12 (`D11`: at least one delivery).

### Library tests

- `crates/poph-store/tests/library.rs` — repository: create/list/count/delete, isolation by org and by agent within the
  same org, agent from another org refused, field validation.
- `crates/poph-agent/tests/file_library.rs` — tool and turn: id of another agent/org refused (including with a
  forged org in the context), non-existent id with a readable error and the turn carrying on, `SendFile` in the `outbox`
  with `blob_ref` and no duplicate on repetition, an agent without the tool does not receive it, an agent with it sees
  the file descriptions, empty library.
- `crates/poph/tests/cli_file.rs` — end-to-end CLI: upload/list/show/delete, blob dedupe by hash, file above 16 MB
  refused, misleading extension refused, errors with exit code 1, `--offline` required, library per agent.

## Files sent to the customer

The file the attendant sends through the Element goes out to WhatsApp, so it uses a separate list. It is also closed:
only the types listed below are accepted, one by one. Anything else is refused.

- **image:** JPEG, PNG, WebP, GIF (WhatsApp shows them as a photo);
- **document:** PDF, Word (.docx), Excel (.xlsx and .xls), PowerPoint (.pptx);
- **audio:** MP3, M4A, OGG/Opus (the format of a voice note recorded in Element), WAV, AMR, AAC, FLAC, AIFF;
- **video:** MP4, M4V, QuickTime (.mov), WebM, Matroska (.mkv), AVI, MPEG, WMV, FLV.

Refused: programs, scripts, archives, old Office (.doc, .ppt), plain text, and anything the content detector does not recognize.
The type is decided by the content. The file name only serves to catch a misleading name (for example, an image named `.pdf`).

Grouping for the name check:

- audio and video are one group: MP4 is a container for both, so an audio file named `.mp4` is not misleading;
- the four image formats are one group: a `.jpg` with PNG content is accepted;
- documents are fine-grained: a PDF named `.docx` is misleading and is refused.

## What is not in the crate

- Writing to the `attachments` table, the library records and the link to the turn engine: those live
  outside this crate (see "Agent file library and `send_file`" above).
- Content validation of images (only the signature is checked; a corrupt image reaches the LLM).
- Cleanup of orphaned blobs and temporary files left by a crash in the middle: that is the retention
  sweep's job (`poph retention run`), not this crate's.
