export type GlyphKind = "cross" | "circle" | "square" | "triangle" | "options" | "l1" | "r1" | "dpad";

/** Neutral face-button glyphs for on-screen hints. */
export function Glyph({ kind, size = 26 }: { kind: GlyphKind; size?: number }) {
  if (kind === "l1" || kind === "r1" || kind === "options") {
    const label = kind === "options" ? "≡" : kind.toUpperCase();
    return (
      <span className="inline-flex items-center justify-center rounded-md border border-white/70 px-1.5 text-[13px] font-semibold leading-none text-white" style={{ height: size * 0.78, minWidth: size }}>
        {label}
      </span>
    );
  }
  const s = size;
  const c = s / 2;
  return (
    <svg width={s} height={s} viewBox={`0 0 ${s} ${s}`} className="flex-none">
      <circle cx={c} cy={c} r={c - 1} fill="rgba(255,255,255,0.14)" stroke="rgba(255,255,255,0.75)" strokeWidth={1.4} />
      {kind === "cross" && <path d={`M${s * 0.33} ${s * 0.33}L${s * 0.67} ${s * 0.67}M${s * 0.67} ${s * 0.33}L${s * 0.33} ${s * 0.67}`} stroke="#fff" strokeWidth={2} strokeLinecap="round" />}
      {kind === "circle" && <circle cx={c} cy={c} r={s * 0.2} stroke="#fff" strokeWidth={2} fill="none" />}
      {kind === "square" && <rect x={s * 0.31} y={s * 0.31} width={s * 0.38} height={s * 0.38} stroke="#fff" strokeWidth={2} fill="none" rx={1} />}
      {kind === "triangle" && <path d={`M${c} ${s * 0.28}L${s * 0.71} ${s * 0.66}H${s * 0.29}Z`} stroke="#fff" strokeWidth={2} fill="none" strokeLinejoin="round" />}
      {kind === "dpad" && <path d={`M${c} ${s * 0.22}V${s * 0.78}M${s * 0.22} ${c}H${s * 0.78}`} stroke="#fff" strokeWidth={2.4} strokeLinecap="round" />}
    </svg>
  );
}

export function HintBar({ items, className = "" }: { items: { g: GlyphKind; label: string }[]; className?: string }) {
  return (
    <div className={`absolute bottom-[44px] right-[96px] flex items-center gap-7 text-[17px] text-white/80 ${className}`}>
      {items.map((it) => (
        <span key={it.label} className="flex items-center gap-2.5">
          <Glyph kind={it.g} />
          {it.label}
        </span>
      ))}
    </div>
  );
}
