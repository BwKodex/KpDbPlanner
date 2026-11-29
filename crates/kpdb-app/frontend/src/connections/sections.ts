// Manifest sections: import Sources (`[sources.<name>]`) and export Targets
// (`[targets.<name>]`). Every change goes through the command layer, so it is
// validated, undoable and unsaved until the user saves the Project. A live
// Source names a saved connection from a list: a URL or password cannot be
// typed into the Project from here.
import type { ManifestSections } from "../generated/ManifestSections";
import type { SourceInput } from "../generated/SourceInput";
import { DIALECTS, messageOf } from "./panel";

export interface SectionsApi {
  sections(): Promise<ManifestSections>;
  setSource(source: SourceInput): Promise<unknown>;
  removeSource(name: string): Promise<unknown>;
  setTarget(name: string, toml: string): Promise<unknown>;
  removeTarget(name: string): Promise<unknown>;
  connectionNames(): Promise<string[]>;
}

const KINDS = ["ddl", "database", "django", "ef"];
const TARGETS = ["django", "ef"];

function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = ""): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
}

const list = (text: string): string[] =>
  text
    .split(/[\n,]/)
    .map((s) => s.trim())
    .filter(Boolean);

export class SectionsPanel {
  private current: ManifestSections = { sources: [], targets: [] };
  private connections: string[] = [];
  private listEl = el("div", "sec-list");
  private fields: Record<string, HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement> = {};
  private connSelect!: HTMLSelectElement;
  private targetName!: HTMLSelectElement;
  private targetToml!: HTMLTextAreaElement;

  constructor(
    private host: HTMLElement,
    private api: SectionsApi,
    private opts: { say(text: string, isError?: boolean): void; changed?: () => void },
  ) {
    host.replaceChildren(el("h3", "", "Project sections"), this.listEl);
    this.buildSourceForm();
    this.buildTargetForm();
    void this.reload();
  }

  async reload(): Promise<void> {
    try {
      this.current = await this.api.sections();
      this.connections = await this.api.connectionNames();
    } catch (e) {
      this.opts.say(messageOf(e), true);
    }
    this.fillConnections();
    this.draw();
    this.loadTarget();
  }

  /** Show the selected Target's settings (empty for one not in the manifest yet). */
  private loadTarget(): void {
    const t = this.current.targets.find((x) => x.name === this.targetName.value);
    this.targetToml.value = t ? t.toml : "";
  }

  private fillConnections(): void {
    const keep = this.connSelect.value;
    this.connSelect.replaceChildren(new Option("(none)", ""), ...this.connections.map((c) => new Option(c, c)));
    this.connSelect.value = this.connections.includes(keep) ? keep : "";
  }

  private draw(): void {
    this.listEl.replaceChildren();
    for (const s of this.current.sources) {
      const row = el("div", "sec");
      row.appendChild(el("strong", "", `source ${s.name}`));
      row.appendChild(
        el("span", "", ` ${s.kind} · ${s.dialect}${s.path ? ` · ${s.path}` : ""}${s.connection ? ` · connection ${s.connection}` : ""}`),
      );
      const edit = el("button", "b-edit-source", "Edit");
      edit.type = "button";
      edit.addEventListener("click", () => {
        this.fields.name.value = s.name;
        this.fields.kind.value = s.kind;
        this.fields.dialect.value = s.dialect;
        this.fields.path.value = s.path ?? "";
        this.connSelect.value = s.connection ?? "";
        this.fields.include.value = s.include.join(", ");
        this.fields.exclude.value = s.exclude.join(", ");
      });
      const del = el("button", "b-remove-source", "Remove");
      del.type = "button";
      del.addEventListener("click", () => void this.run(() => this.api.removeSource(s.name)));
      row.append(edit, del);
      this.listEl.appendChild(row);
    }
    for (const t of this.current.targets) {
      const row = el("div", "sec");
      row.appendChild(el("strong", "", `target ${t.name}`));
      const edit = el("button", "b-edit-target", "Edit");
      edit.type = "button";
      edit.addEventListener("click", () => {
        this.targetName.value = t.name;
        this.targetToml.value = t.toml;
      });
      const del = el("button", "b-remove-target", "Remove");
      del.type = "button";
      del.addEventListener("click", () => void this.run(() => this.api.removeTarget(t.name)));
      row.append(edit, del);
      this.listEl.appendChild(row);
    }
    if (this.current.sources.length + this.current.targets.length === 0) {
      this.listEl.appendChild(el("p", "hint", "No Sources or Targets yet."));
    }
  }

  private async run(f: () => Promise<unknown>): Promise<void> {
    try {
      await f();
      this.opts.changed?.();
    } catch (e) {
      this.opts.say(messageOf(e), true);
      return;
    }
    await this.reload();
  }

  private buildSourceForm(): void {
    const form = el("div", "src-form");
    form.appendChild(el("h4", "", "Import Source"));
    const add = (name: string, label: string, node: HTMLInputElement | HTMLSelectElement) => {
      node.name = name;
      const wrap = el("label", "", `${label} `);
      wrap.appendChild(node);
      form.appendChild(wrap);
      this.fields[name] = node;
    };
    add("name", "Name", el("input"));
    const kind = el("select");
    for (const k of KINDS) kind.appendChild(new Option(k, k));
    add("kind", "Kind", kind);
    const dialect = el("select");
    for (const d of DIALECTS) dialect.appendChild(new Option(d, d));
    add("dialect", "Dialect", dialect);
    add("path", "Path (SQL file or folder, code folder)", el("input"));
    this.connSelect = el("select");
    add("connection", "Saved connection (live databases)", this.connSelect);
    add("include", "Include (patterns, comma separated)", el("input"));
    add("exclude", "Exclude", el("input"));
    const save = el("button", "b-save-source", "Save Source");
    save.type = "button";
    save.addEventListener("click", () => {
      const v = (n: string) => this.fields[n].value.trim();
      const input: SourceInput = {
        name: v("name"),
        kind: v("kind"),
        dialect: v("dialect"),
        path: v("path") || null,
        connection: this.connSelect.value || null,
        include: list(v("include")),
        exclude: list(v("exclude")),
      };
      void this.run(() => this.api.setSource(input));
    });
    form.appendChild(save);
    form.appendChild(el("p", "hint", "Edits are unsaved until you save the Project, and can be undone."));
    this.host.appendChild(form);
  }

  private buildTargetForm(): void {
    const form = el("div", "tgt-form");
    form.appendChild(el("h4", "", "Export Target"));
    this.targetName = el("select");
    this.targetName.name = "target-name";
    for (const t of TARGETS) this.targetName.appendChild(new Option(t, t));
    this.targetName.addEventListener("change", () => this.loadTarget());
    form.appendChild(this.targetName);
    this.targetToml = el("textarea");
    this.targetToml.name = "target-toml";
    this.targetToml.rows = 6;
    this.targetToml.placeholder = 'default_app = "core"';
    form.appendChild(this.targetToml);
    const save = el("button", "b-save-target", "Save Target");
    save.type = "button";
    save.addEventListener("click", () => void this.run(() => this.api.setTarget(this.targetName.value, this.targetToml.value)));
    form.appendChild(save);
    this.host.appendChild(form);
  }
}
