export type GlyphKind = "cross" | "circle" | "square" | "triangle" | "options" | "l1" | "r1" | "dpad";

/** Neutral face-button glyphs for on-screen hints (14% fill, 75% ring stroke). */
export function Glyph({
  kind,
  size = 28,
  inverted = false,
}: {
  kind: GlyphKind;
  size?: number;
  inverted?: boolean;
}) {
  const fill = inverted ? "rgba(10,12,17,0.08)" : "rgba(255,255,255,0.14)";
  const stroke = inverted ? "rgba(10,12,17,0.62)" : "rgba(255,255,255,0.75)";
  const ink = inverted ? "#0a0c11" : "#ffffff";

  if (kind === "l1" || kind === "r1" || kind === "options") {
    const label = kind === "options" ? "≡" : kind.toUpperCase();
    return (
      <span
        className="inline-flex flex-none items-center justify-center rounded-[7px] px-2 text-[14px] font-bold leading-none"
        style={{
          height: Math.round(size * 0.86),
          minWidth: Math.round(size * 1.25),
          background: fill,
          boxShadow: `inset 0 0 0 1.5px ${stroke}`,
          color: ink,
        }}
      >
        {label}
      </span>
    );
  }

  const s = size;
  const c = s / 2;
  return (
    <svg width={s} height={s} viewBox={`0 0 ${s} ${s}`} className="flex-none" aria-hidden="true">
      <circle cx={c} cy={c} r={c - 1} fill={fill} stroke={stroke} strokeWidth={1.5} />
      {kind === "cross" && (
        <path
          d={`M${s * 0.33} ${s * 0.33}L${s * 0.67} ${s * 0.67}M${s * 0.67} ${s * 0.33}L${s * 0.33} ${s * 0.67}`}
          stroke={ink}
          strokeWidth={2}
          strokeLinecap="round"
        />
      )}
      {kind === "circle" && <circle cx={c} cy={c} r={s * 0.2} stroke={ink} strokeWidth={2} fill="none" />}
      {kind === "square" && (
        <rect
          x={s * 0.31}
          y={s * 0.31}
          width={s * 0.38}
          height={s * 0.38}
          stroke={ink}
          strokeWidth={2}
          fill="none"
          rx={1}
        />
      )}
      {kind === "triangle" && (
        <path
          d={`M${c} ${s * 0.28}L${s * 0.71} ${s * 0.66}H${s * 0.29}Z`}
          stroke={ink}
          strokeWidth={2}
          fill="none"
          strokeLinejoin="round"
        />
      )}
      {kind === "dpad" && (
        <path
          d={`M${c} ${s * 0.24}V${s * 0.76}M${s * 0.24} ${c}H${s * 0.76}`}
          stroke={ink}
          strokeWidth={2.2}
          strokeLinecap="round"
        />
      )}
    </svg>
  );
}

export function HintBar({
  items,
  className = "",
  align = "right",
}: {
  items: { g: GlyphKind; label: string }[];
  className?: string;
  align?: "left" | "right";
}) {
  const pos = align === "left" ? "left-[96px]" : "right-[96px]";
  return (
    <div
      className={`ms-hint-bar pointer-events-none absolute bottom-[38px] z-20 flex items-center gap-7 text-[17px] text-white/85 ${pos} ${className}`}
    >
      {items.map((it) => (
        <span key={it.label} className="flex items-center gap-2.5 whitespace-nowrap">
          <Glyph kind={it.g} size={28} />
          <span>{it.label}</span>
        </span>
      ))}
    </div>
  );
}
