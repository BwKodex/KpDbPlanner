# Project files keep their line endings (CRLF stays CRLF)

Status: accepted. Found when CI first ran on Windows, where a checkout with git's `autocrlf` leaves CRLF in every text file.

## The problem

Reading a CRLF Project always worked: the TOML parser accepts it, and diagnostics and line numbers are the same as for LF. Writing did not. The TOML library we edit with (`toml_edit`) turns CRLF into LF when it parses, so a file we rewrote came back with **every** line ending changed, including all the lines the edit never touched. Editing a command, converting between single-file and split storage, and migrating all did this. That breaks the promise that Project files are diff-friendly: in a repository that stores CRLF, the first save shows a diff on every line.

## The rule

- **Work on LF internally.** Files are normalised when read (`eol::normalize`), so every comparison, parse and patch runs on LF text.
- **Write back the file's own style.** Each file's style is remembered (`eol::detect`) and applied on write (`eol::encode`). The `Session` keeps one per file; `convert` and `migrate` do the same for the files they rewrite.
- **A file that mixes the two** is written in the style most of its lines use (LF when equal). It is made uniform on its next write; a file that is not edited is not rewritten.
- **A new file follows the manifest's style** (Group files, Layouts, Baselines, the guide).
- **"Changed on disk" ignores line endings alone**, and compares normalised text, so a Project does not look modified just because a checkout converted it.
- **Code that writes Project files itself** (the Django and EF sync) uses `Session::file_text_for_disk` and compares normalised text, so an unchanged file is not rewritten. Code files that sync patches or regenerates keep their own style too.

## What this does not do

- Generated output (exports) is written LF. Re-running an export over files a checkout turned into CRLF rewrites them, as it did before.
- Only line endings are preserved, not other whitespace the parser may normalise.
- A lone `\r` is left as it is.

## Tests

`kpdb-core/tests/line_endings.rs` edits, saves, converts, migrates and undoes on CRLF, LF, mixed and split Projects and compares bytes. `kpdb-cli/tests/sync_django.rs` and `sync_ef.rs` run a full sync over CRLF Projects and code and check that nothing unchanged is rewritten.
