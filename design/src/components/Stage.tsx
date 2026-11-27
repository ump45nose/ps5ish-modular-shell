import { useLayoutEffect, useState, type ReactNode } from "react";

export const W = 1920;
export const H = 1080;

/** Fixed 1920×1080 TV canvas, letterboxed and uniformly scaled to the viewport. */
export function Stage({ children }: { children: ReactNode }) {
  const [scale, setScale] = useState(1);
  useLayoutEffect(() => {
    const fit = () => setScale(Math.min(window.innerWidth / W, window.innerHeight / H));
    fit();
    window.addEventListener("resize", fit);
    return () => window.removeEventListener("resize", fit);
  }, []);
  return (
    <div className="fixed inset-0 flex items-center justify-center overflow-hidden bg-black">
      <div
        className="relative flex-none overflow-hidden"
        style={{ width: W, height: H, transform: `scale(${scale})`, background: "var(--surface)" }}
      >
        {children}
      </div>
    </div>
  );
}
