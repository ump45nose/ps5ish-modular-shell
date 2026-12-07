import { AnimatePresence, motion } from "motion/react";
import { AlertTriangle, Info } from "lucide-react";
import { useToasts } from "../lib/toast";
import { TrophyIcon, TIER_NAME } from "./TrophyIcon";
import { SmartImg } from "./SmartImg";

export function Toasts() {
  const list = useToasts();
  return (
    <div className="pointer-events-none absolute right-[104px] top-[134px] z-[60] flex flex-col items-end gap-3.5">
      <AnimatePresence>
        {list.map((t) => (
          <motion.div
            key={t.id}
            layout
            initial={{ opacity: 0, x: 60, scale: 0.96 }}
            animate={{ opacity: 1, x: 0, scale: 1 }}
            exit={{ opacity: 0, x: 40 }}
            transition={{ duration: 0.35, ease: [0.2, 0.7, 0.2, 1] }}
          >
            {t.kind === "platinum" ? (
              <Platinum t={t} />
            ) : (
              <div
                className="blur-surface flex w-[520px] items-center gap-5 rounded-[20px] border border-white/10 px-5 py-4 shadow-2xl"
                style={{ background: "rgba(18,21,30,.9)" }}
              >
                {t.kind === "trophy" ? (
                  <SmartImg
                    srcs={[t.icon]}
                    className="h-[68px] w-[68px] rounded-[12px] object-cover"
                    fallback={
                      <span className="flex h-[68px] w-[68px] items-center justify-center rounded-[12px] bg-white/8">
                        <TrophyIcon tier={t.tier ?? "bronze"} size={46} />
                      </span>
                    }
                  />
                ) : t.kind === "error" ? (
                  <span className="flex h-[52px] w-[52px] flex-none items-center justify-center rounded-full bg-rose-500/20 text-rose-300">
                    <AlertTriangle size={24} />
                  </span>
                ) : (
                  <span className="flex h-[52px] w-[52px] flex-none items-center justify-center rounded-full bg-white/10">
                    <Info size={24} />
                  </span>
                )}
                <div className="min-w-0 flex-1">
                  {t.kind === "trophy" && <div className="text-[15px] text-white/60">你获得了一个奖杯</div>}
                  <div className="truncate text-[21px] font-medium">{t.title}</div>
                  {t.body && <div className="truncate text-[16px] text-white/55">{t.body}</div>}
                </div>
                {t.kind === "trophy" && t.tier && <TrophyIcon tier={t.tier} size={40} />}
              </div>
            )}
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  );
}

function Platinum({ t }: { t: ReturnType<typeof useToasts>[number] }) {
  const sparks = Array.from({ length: 14 }, (_, i) => (i / 14) * Math.PI * 2);
  return (
    <div
      className="relative rounded-[24px] p-[2px] shadow-[0_20px_60px_rgba(80,130,220,.35)]"
      style={{
        background: "linear-gradient(120deg,#8fb2e6,#ffffff,#a9c4ef,#e9f1ff,#8fb2e6)",
        backgroundSize: "200% 100%",
        animation: "metal 3s linear infinite",
      }}
    >
      <div
        className="sweep relative flex w-[680px] items-center gap-6 overflow-hidden rounded-[22px] px-6 py-5"
        style={{ background: "linear-gradient(120deg, rgba(20,28,48,.96), rgba(10,14,24,.96))" }}
      >
        <div className="relative flex h-[96px] w-[96px] flex-none items-center justify-center">
          {sparks.map((a, i) => (
            <motion.span
              key={i}
              className="absolute h-1.5 w-1.5 rounded-full bg-white"
              initial={{ x: 0, y: 0, opacity: 1 }}
              animate={{ x: Math.cos(a) * 70, y: Math.sin(a) * 70, opacity: 0 }}
              transition={{ duration: 1.2, delay: 0.15, ease: "easeOut" }}
              style={{ boxShadow: "0 0 10px #bcd6ff" }}
            />
          ))}
          <motion.div
            initial={{ scale: 0.4, rotate: -20 }}
            animate={{ scale: 1, rotate: 0 }}
            transition={{ type: "spring", stiffness: 260, damping: 14 }}
          >
            <TrophyIcon tier="platinum" size={88} glow />
          </motion.div>
        </div>
        <div className="min-w-0 flex-1">
          <div className="metal-text text-[16px] font-semibold tracking-[0.2em]">
            {TIER_NAME.platinum}
          </div>
          <div className="mt-1 truncate text-[25px] font-semibold">{t.title}</div>
          <div className="truncate text-[16px] text-white/65">{t.body}</div>
        </div>
        {t.image && (
          <SmartImg
            srcs={[t.image]}
            className="h-[96px] w-[96px] rounded-[14px] object-cover"
            style={{ objectPosition: "50% 22%" }}
          />
        )}
      </div>
    </div>
  );
}
