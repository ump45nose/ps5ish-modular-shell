import type { CSSProperties, ReactNode } from "react";
import { useSettings } from "../lib/settings";

/** Layout annotation shown only when 规格标注 is enabled. */
export function Spec({ children, style }: { children: ReactNode; style: CSSProperties }) {
  const { s } = useSettings();
  if (!s.specs) return null;
  return (
    <div
      className="pointer-events-none absolute z-50 whitespace-nowrap rounded-[6px] border border-cyan-300/80 bg-cyan-400/90 px-2 py-0.5 text-[13px] font-medium text-black shadow-lg"
      style={style}
    >
      {children}
    </div>
  );
}
