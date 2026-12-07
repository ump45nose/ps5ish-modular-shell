export function Eq({ playing = true, className = "" }: { playing?: boolean; className?: string }) {
  return (
    <span className={`eq inline-flex h-[16px] items-end gap-[3px] ${className}`}>
      {[0, 180, 360, 90].map((d, i) => (
        <span
          key={i}
          style={{
            height: 16,
            animationDelay: `${d}ms`,
            animationPlayState: playing ? "running" : "paused",
          }}
        />
      ))}
    </span>
  );
}
