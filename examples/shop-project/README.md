# shop-project

A demo KpDbPlanner Project for an online shop: about 100 Tables in nested Groups (catalog, sales, billing, fulfilment, customers, support, marketing, analytics, platform), plus enums, views, comments and a Mermaid diagram (see the `sales_order` Table comment).

It uses split storage: each Group is a folder with a `group.toml`. Layouts are in `layouts/`. `KPDB_GUIDE.md` describes the format for people and agents.

```sh
kpdb validate -p examples/shop-project
kpdb list -p examples/shop-project
```

Open the folder in the KpDbPlanner app to see it on the canvas.

## The 5,000-Table scale Project

The synthetic scale Project is generated, never committed:

```sh
examples/generate-scale-project.sh            # writes target/scale-project
examples/generate-scale-project.sh /some/dir  # or anywhere else
```

This runs `cargo run --release -p kpdb-app --example sample_project -- <dir> full` (5,000 Tables, 10 Fields each, 50 Groups). Use `small` instead of `full` for 60 Tables.
