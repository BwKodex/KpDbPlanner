// The terminal tabs' state, free of the DOM and of xterm so it is testable:
// which tabs exist, which is active, and where each tab's output goes. The
// shell itself runs in the Rust core (see src/terminal.rs); this only
// mirrors what the panel shows.
import type { TerminalExit } from "../generated/TerminalExit";
import type { TerminalInfo } from "../generated/TerminalInfo";
import type { TerminalOutput } from "../generated/TerminalOutput";
import type { TerminalPreset } from "../generated/TerminalPreset";

export interface TerminalApi {
  open(rows: number, cols: number): Promise<TerminalInfo>;
  write(id: number, data: string): Promise<void>;
  resize(id: number, rows: number, cols: number): Promise<void>;
  close(id: number): Promise<void>;
  presets(): Promise<TerminalPreset[]>;
  savePreset(preset: TerminalPreset): Promise<void>;
  deletePreset(name: string): Promise<void>;
}

export interface Tab {
  id: number;
  title: string;
  exited: boolean;
  code: number | null;
}

export class TerminalTabs {
  tabs: Tab[] = [];
  activeId: number | null = null;
  private counter = 0;
  private sinks = new Map<number, (data: string) => void>();
  private pending = new Map<number, string[]>();
  private closed = new Set<number>();

  constructor(
    readonly api: TerminalApi,
    private onChange: () => void,
  ) {}

  /** Open a shell tab in the Project root and make it the active one. */
  async newTab(rows: number, cols: number, title?: string): Promise<Tab> {
    const info = await this.api.open(rows, cols);
    this.counter += 1;
    const tab: Tab = { id: info.id, title: title ?? `Terminal ${this.counter}`, exited: false, code: null };
    this.tabs = [...this.tabs, tab];
    this.activeId = tab.id;
    this.onChange();
    return tab;
  }

  /** Run a saved preset: a new tab named after it, the command typed and entered. */
  async runPreset(preset: TerminalPreset, rows: number, cols: number): Promise<Tab> {
    const tab = await this.newTab(rows, cols, preset.name);
    await this.api.write(tab.id, `${preset.command}\r`);
    return tab;
  }

  activate(id: number) {
    if (this.tabs.some((t) => t.id === id)) {
      this.activeId = id;
      this.onChange();
    }
  }

  async close(id: number): Promise<void> {
    const at = this.tabs.findIndex((t) => t.id === id);
    if (at < 0) return;
    this.tabs = this.tabs.filter((t) => t.id !== id);
    this.sinks.delete(id);
    this.pending.delete(id);
    this.closed.add(id);
    if (this.activeId === id) {
      this.activeId = (this.tabs[at] ?? this.tabs[at - 1])?.id ?? null;
    }
    this.onChange();
    await this.api.close(id);
  }

  /** Route a tab's output to the view; whatever came earlier is replayed. */
  subscribe(id: number, sink: (data: string) => void) {
    this.sinks.set(id, sink);
    for (const chunk of this.pending.get(id) ?? []) sink(chunk);
    this.pending.delete(id);
  }

  handleOutput(ev: TerminalOutput) {
    // Output can arrive before `open` resolved, so unknown ids are buffered too.
    if (this.closed.has(ev.id)) return;
    const sink = this.sinks.get(ev.id);
    if (sink) sink(ev.data);
    else this.pending.set(ev.id, [...(this.pending.get(ev.id) ?? []), ev.data]);
  }

  handleExit(ev: TerminalExit) {
    this.tabs = this.tabs.map((t) => (t.id === ev.id ? { ...t, exited: true, code: ev.code } : t));
    this.onChange();
  }
}
