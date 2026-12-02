// Manifest sections: import Sources (`[sources.<name>]`) and export Targets
// (`[targets.<name>]`). Every change goes through the command layer, so it is
// validated, undoable and unsaved until the user saves the Project. A live
// Source names a saved connection from a list: a URL or password cannot be
// typed into the Project from here.
import type { ManifestSections } from "../generated/ManifestSections";
import type { SourceInput } from "../generated/SourceInput";
import { DIALECTS, messageOf } from "./panel";
import { checkSource, dialectHint, helpFor, relativeTo, type Browse } from "./sourceHelp";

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
  private pathLabel!: HTMLElement;
  private pathHint!: HTMLElement;
  private dialectNote!: HTMLElement;
  private browseBtn!: HTMLButtonElement;
  private targetName!: HTMLSelectElement;
  private targetToml!: HTMLTextAreaElement;

  constructor(
    private host: HTMLElement,
    private api: SectionsApi,
    private opts: {
      say(text: string, isError?: boolean): void;
      changed?: () => void;
      /** The Project folder, to store picked paths relative to it. */
      projectDir?: () => string | null;
      /** Let the user pick a folder or file; `null` when cancelled. */
      pick?: (what: Exclude<Browse, null>, title: string) => Promise<string | null>;
    },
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
        this.showKindHelp();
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

  private async run(f: () => Promise<unknown>, done?: string): Promise<void> {
    try {
      await f();
      this.opts.changed?.();
    } catch (e) {
      this.opts.say(messageOf(e), true);
      return;
    }
    await this.reload();
    if (done) this.opts.say(done);
  }

  /** The Path field's label, example and explanation follow the Source's kind. */
  private showKindHelp(): void {
    const kind = this.fields.kind.value;
    const help = helpFor(kind);
    this.pathLabel.textContent = help.label;
    (this.fields.path as HTMLInputElement).placeholder = help.placeholder;
    this.pathHint.textContent = help.hint;
    this.dialectNote.textContent = dialectHint(kind);
    this.browseBtn.hidden = !help.browse || !this.opts.pick;
    this.browseBtn.textContent = help.browse === "file" ? "Browse file…" : "Browse folder…";
  }

  private async browse(): Promise<void> {
    const help = helpFor(this.fields.kind.value);
    if (!help.browse || !this.opts.pick) return;
    const picked = await this.opts.pick(help.browse, `Choose the ${help.label.toLowerCase()}`);
    if (!picked) return;
    // relative to the Project when they share a root, so the Project can be shared
    (this.fields.path as HTMLInputElement).value = relativeTo(this.opts.projectDir?.() ?? null, picked);
  }

  private buildSourceForm(): void {
    const form = el("div", "src-form");
    form.appendChild(el("h4", "", "Import Source"));
    const add = (name: string, label: string, node: HTMLInputElement | HTMLSelectElement): HTMLElement => {
      node.name = name;
      const wrap = el("label", "");
      const text = el("span", "lbl", `${label} `);
      wrap.append(text, node);
      form.appendChild(wrap);
      this.fields[name] = node;
      return text;
    };
    const nameInput = el("input");
    nameInput.placeholder = "e.g. shop-django";
    add("name", "Name", nameInput);
    const kind = el("select");
    for (const k of KINDS) kind.appendChild(new Option(k, k));
    add("kind", "Kind", kind);
    const dialect = el("select");
    for (const d of DIALECTS) dialect.appendChild(new Option(d, d));
    add("dialect", "Dialect", dialect);
    this.dialectNote = el("p", "hint dialect-hint");
    form.appendChild(this.dialectNote);
    this.pathLabel = add("path", "Path", el("input"));
    this.browseBtn = el("button", "b-browse", "Browse…");
    this.browseBtn.type = "button";
    this.browseBtn.addEventListener("click", () => void this.browse());
    form.appendChild(this.browseBtn);
    this.pathHint = el("p", "hint path-hint");
    form.appendChild(this.pathHint);
    this.connSelect = el("select");
    add("connection", "Saved connection (live databases)", this.connSelect);
    add("include", "Include (patterns, comma separated)", el("input"));
    add("exclude", "Exclude", el("input"));
    kind.addEventListener("change", () => this.showKindHelp());
    this.showKindHelp();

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
      // say what is wrong before asking the core (it checks again)
      const problem = checkSource(input);
      if (problem) {
        this.opts.say(problem, true);
        return;
      }
      void this.run(() => this.api.setSource(input), `Source "${input.name}" saved. It is written to the Project's files when you save the Project.`);
    });
    form.appendChild(save);
    form.appendChild(el("p", "hint", "A Source is part of the Project's manifest: the change is unsaved until you save the Project, and can be undone."));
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
