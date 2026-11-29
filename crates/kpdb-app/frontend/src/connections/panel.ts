// The connection manager: saved connections live in the app settings, the
// password in the OS keychain (the core does both). This panel never shows
// or keeps a stored password: the field is write-only and cleared after a save.
import type { CommandError } from "../generated/CommandError";
import type { ConnectionDto } from "../generated/ConnectionDto";
import type { ConnectionInput } from "../generated/ConnectionInput";

export interface ConnectionsApi {
  list(): Promise<ConnectionDto[]>;
  save(input: ConnectionInput): Promise<ConnectionDto>;
  remove(name: string): Promise<void>;
}

export const DIALECTS = ["postgresql", "mysql", "mariadb", "mssql", "sqlite"];

export function messageOf(e: unknown): string {
  const c = e as Partial<CommandError> | undefined;
  if (c && Array.isArray(c.diagnostics) && c.diagnostics.length > 0) {
    return c.diagnostics.map((d) => `${d.code}: ${d.message}`).join("; ");
  }
  return String(e);
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = ""): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
}

export class ConnectionsPanel {
  private list: ConnectionDto[] = [];
  private listEl = el("div", "conn-list");
  private form = el("div", "conn-form");
  private fields: Record<string, HTMLInputElement | HTMLSelectElement> = {};

  constructor(
    host: HTMLElement,
    private api: ConnectionsApi,
    private opts: { say(text: string, isError?: boolean): void },
  ) {
    host.replaceChildren(el("h3", "", "Connections"), this.listEl, this.form);
    host.insertBefore(
      el(
        "p",
        "hint",
        "Connections are saved on this machine, never in the Project. Passwords go to the OS keychain.",
      ),
      this.listEl,
    );
    this.buildForm();
    void this.reload();
  }

  async reload(): Promise<void> {
    try {
      this.list = await this.api.list();
    } catch (e) {
      this.opts.say(messageOf(e), true);
    }
    this.drawList();
  }

  private drawList(): void {
    this.listEl.replaceChildren();
    for (const c of this.list) {
      const row = el("div", "conn");
      const where = c.dialect === "sqlite" ? c.database : `${c.host ?? "localhost"}${c.port ? `:${c.port}` : ""}/${c.database}`;
      row.appendChild(el("strong", "", c.name));
      row.appendChild(
        el(
          "span",
          "",
          ` ${c.dialect} · ${where}${c.user ? ` · ${c.user}` : ""} · ${c.has_secret ? "password in the OS keychain" : "no password"}`,
        ),
      );
      const edit = el("button", "b-edit", "Edit");
      edit.type = "button";
      edit.addEventListener("click", () => this.edit(c));
      const del = el("button", "b-delete", "Delete");
      del.type = "button";
      del.addEventListener("click", () => void this.remove(c.name));
      row.append(edit, del);
      this.listEl.appendChild(row);
    }
  }

  private buildForm(): void {
    const field = (name: string, label: string, type = "text") => {
      const wrap = el("label", "", `${label} `);
      const input = el("input");
      input.name = name;
      input.type = type;
      wrap.appendChild(input);
      this.form.appendChild(wrap);
      this.fields[name] = input;
      return input;
    };
    field("name", "Name");
    const dialect = el("select");
    dialect.name = "dialect";
    for (const d of DIALECTS) dialect.appendChild(new Option(d, d));
    const dl = el("label", "", "Dialect ");
    dl.appendChild(dialect);
    this.form.appendChild(dl);
    this.fields.dialect = dialect;
    field("host", "Host");
    field("port", "Port", "number");
    field("database", "Database (SQLite: file path)");
    field("user", "User");
    const pw = field("password", "Password", "password");
    pw.autocomplete = "new-password";
    pw.placeholder = "write-only";
    const save = el("button", "b-save", "Save connection");
    save.type = "button";
    save.addEventListener("click", () => void this.save());
    this.form.appendChild(save);
  }

  private val(name: string): string {
    return this.fields[name].value.trim();
  }

  private edit(c: ConnectionDto): void {
    this.fields.name.value = c.name;
    this.fields.dialect.value = c.dialect;
    this.fields.host.value = c.host ?? "";
    this.fields.port.value = c.port ? String(c.port) : "";
    this.fields.database.value = c.database;
    this.fields.user.value = c.user ?? "";
    // the stored password is never shown
    this.fields.password.value = "";
    (this.fields.password as HTMLInputElement).placeholder = c.has_secret ? "unchanged (leave empty to keep)" : "write-only";
  }

  private async save(): Promise<void> {
    const port = this.val("port");
    const password = this.fields.password.value;
    const input: ConnectionInput = {
      name: this.val("name"),
      dialect: this.val("dialect"),
      host: this.val("host") || null,
      port: port ? Number(port) : null,
      database: this.val("database"),
      user: this.val("user") || null,
      // null keeps the stored password; only a typed one replaces it
      password: password === "" ? null : password,
    };
    try {
      await this.api.save(input);
      this.opts.say(`Saved connection ${input.name}`);
    } catch (e) {
      this.opts.say(messageOf(e), true);
      return;
    }
    for (const f of Object.values(this.fields)) {
      if (f.tagName === "INPUT") f.value = "";
    }
    (this.fields.password as HTMLInputElement).placeholder = "write-only";
    await this.reload();
  }

  private async remove(name: string): Promise<void> {
    try {
      await this.api.remove(name);
    } catch (e) {
      this.opts.say(messageOf(e), true);
    }
    await this.reload();
  }
}
