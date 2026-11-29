// Decoder for the compact binary scene (see `src/scene_bin.rs` for the layout).
import type { HiddenItem } from "./generated/HiddenItem";
import type { Scene } from "./generated/Scene";
import type { SceneLink } from "./generated/SceneLink";
import type { SceneNode } from "./generated/SceneNode";

export function decodeScene(buf: ArrayBuffer): Scene {
  const dv = new DataView(buf);
  let p = 0;
  const u32 = () => {
    const v = dv.getUint32(p, true);
    p += 4;
    return v;
  };
  const i32 = () => {
    const v = dv.getInt32(p, true);
    p += 4;
    return v;
  };
  if (u32() !== 0x3153504b) throw new Error("not a scene (bad magic)");
  const units = u32();
  const count = u32();
  const ends = new Uint32Array(count);
  for (let i = 0; i < count; i++) ends[i] = u32();
  const blobLen = u32();
  const blob = new TextDecoder().decode(new Uint8Array(buf, p, blobLen));
  p += blobLen;
  if (blob.length !== units) throw new Error("scene string table is corrupt");
  const str = (i: number) => blob.slice(i === 0 ? 0 : ends[i - 1], ends[i]);
  const cache: (string | undefined)[] = new Array(count);
  const s = (i: number) => (cache[i] ??= str(i));
  const opt = (i: number) => (i < 0 ? null : s(i));
  const num = (i: number) => (i < 0 ? null : i);

  const layout = opt(i32());
  const label_color = s(u32());
  const n = u32();
  const nodes: SceneNode[] = new Array(n);
  for (let k = 0; k < n; k++) {
    const id = s(i32());
    const kind = s(i32());
    const parent = opt(i32());
    const label = s(i32());
    const x = i32(), y = i32(), w = i32(), h = i32();
    const anchor_x = i32(), anchor_y = i32(), rel_x = i32(), rel_y = i32();
    const collapsed = i32() !== 0;
    const table_count = num(i32());
    const group_count = num(i32());
    const object_count = num(i32());
    const fill = opt(i32());
    const pn = i32();
    const preview: string[] = [];
    for (let j = 0; j < pn; j++) preview.push(s(i32()));
    nodes[k] = {
      id, kind, parent, label, x, y, w, h, anchor_x, anchor_y, rel_x, rel_y,
      collapsed, table_count, group_count, object_count, preview, fill,
    };
  }
  const hn = u32();
  const hidden: HiddenItem[] = [];
  for (let k = 0; k < hn; k++) hidden.push({ id: s(i32()), kind: s(i32()), label: s(i32()) });
  const ln = u32();
  const links: SceneLink[] = new Array(ln);
  for (let k = 0; k < ln; k++) links[k] = { from: s(i32()), to: s(i32()), kind: s(i32()) };
  return { layout, nodes, label_color, hidden, links };
}
