import { useEffect, useState, type CSSProperties, type ReactNode } from "react";

/** Tries each source in order; renders the fallback when all fail (missing cover / logo states). */
export function SmartImg({ srcs, className, style, fallback, alt = "" }: { srcs: (string | null | undefined)[]; className?: string; style?: CSSProperties; fallback?: ReactNode; alt?: string }) {
  const list = srcs.filter(Boolean) as string[];
  const [i, setI] = useState(0);
  const key = list.join("|");
  useEffect(() => setI(0), [key]);
  if (i >= list.length) return <>{fallback ?? null}</>;
  return <img src={list[i]} alt={alt} draggable={false} className={className} style={style} onError={() => setI((n) => n + 1)} />;
}
