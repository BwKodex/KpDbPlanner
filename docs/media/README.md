# README media manifest

The images and animations that the root `README.md` links. They are captured by hand (issue #68) from `examples/shop-project` and the generated scale Project (`examples/generate-scale-project.sh`), never from private data. Until they are committed, `README.md` shows broken images; that is a known gap, not a README bug.

## Required files

Each GIF: under about 5 MB, 1000 px wide, 12-15 fps, dark mode (except tour 6). The whole folder: about 25 MB at most. Stills: about 1600 px wide, one dark and one light each.

| File | What it shows |
| --- | --- |
| `tour-1-scale.gif` | Zoom from the 5,000-Table scale Project overview into a Group, then a Table |
| `tour-2-groups.gif` | Collapse and expand nested Groups, drag a Table into a Group, Group colours |
| `tour-3-editing.gif` | Inspector, add a Field, drag a foreign key, problems badge stays clean |
| `tour-4-arrange.gif` | Auto-arrange a tangled Group in one click |
| `tour-5-agents.gif` | Scripted edit of the TOML in the integrated terminal plus `kpdb validate`; the canvas updates live (no agent product shown) |
| `tour-6-export-themes.gif` | Run an export, then toggle dark and light (shows both themes) |
| `hero-dark.png`, `hero-light.png` | Overview of `examples/shop-project` (hero, theme-matched with `<picture>`) |
| `group-dark.png`, `group-light.png` | Group close-up with readable Tables (theme-matched with `<picture>`) |
| `inspector-dark.png`, `inspector-light.png` | Inspector with the comment popup |
| `print-dark.png`, `print-light.png` | Print preview |
| `toml-dark.png`, `toml-light.png` | TOML beside the canvas |

The old `docs/preview/` PNGs are removed by #68 when these land.

## The README check and missing media

`cargo test -p kpdb-cli --test readme -- --include-ignored` (run by the Linux job in `.github/workflows/ci.yml`) checks the README: relative links, every `kpdb` command and flag against `kpdb --help`, the demo Project, the size budgets, and that the README and this manifest list the same files.

Whether the files above exist is a separate test, `required_media_files_exist`, so a missing asset is reported on its own and never hides another failure. While capture (#68) is pending, CI sets `KPDB_README_ALLOW_MISSING_MEDIA=1`: the test prints the missing files and passes. When the media is committed, delete that variable from the CI step so a missing file fails the build. To see the gap locally, run the command above without the variable.

## Capture steps

To be recorded here by #68: the exact commands and tool flags that worked.
