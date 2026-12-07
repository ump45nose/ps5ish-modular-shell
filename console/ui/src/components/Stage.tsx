import { useLayoutEffect, useState, type ReactNode } from "react";
import { useSettings } from "../lib/settings";

export const W = 1920;
export const H = 1080;

/** Fixed 1920x1080 TV canvas, uniformly scaled to the viewport. */
export function Stage({ children, transparent = false }: { children: ReactNode; transparent?: boolean }) {
  const { s } = useSettings();
  const [scale, setScale] = useState(1);
  useLayoutEffect(() => {
    const fit = () => setScale(Math.min(window.innerWidth / W, window.innerHeight / H));
    fit();
    window.addEventListener("resize", fit);
    return () => window.removeEventListener("resize", fit);
  }, []);
  const safeFactor = transparent ? 1 : Math.max(90, Math.min(100, s.safeArea)) / 100;
  return (
    <div
      className={`fixed inset-0 flex items-center justify-center overflow-hidden ${transparent ? "bg-transparent" : "bg-black"}`}
    >
      <div
        className="relative flex-none overflow-hidden"
        style={{
          width: W,
          height: H,
          transform: `scale(${scale * safeFactor})`,
          background: transparent ? "transparent" : "var(--surface)",
        }}
      >
        {children}
      </div>
    </div>
  );
}
