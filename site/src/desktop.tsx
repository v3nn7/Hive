import { useEffect, useRef, useState } from "react";

import { Icon } from "./icon";
import wallpaperDark from "./images/wallpaper-dark.webp";
import wallpaperLight from "./images/wallpaper-light.webp";

// Hive 1.151.0.3 release notes, opening the VS Code 1.151.0 source, median of 5 runs.
const benchmark = [
  {
    name: "Ready (CPU settled)",
    rows: [
      ["Hive", 1.14, "1.14 s"],
      ["VS Code", 11.98, "11.98 s"],
      ["Zed", 0.53, "0.53 s"],
    ],
  },
  {
    name: "Peak memory",
    rows: [
      ["Hive", 215, "215 MiB"],
      ["VS Code", 1190, "1190 MiB"],
      ["Zed", 181, "181 MiB"],
    ],
  },
] as const;

export function Desktop() {
  const clock = useClock();
  return (
    <figure className="group relative mt-[38px] aspect-square w-full max-w-[976px] overflow-hidden rounded-[17px] border border-line sm:aspect-[1.42]">
      <picture>
        <source srcSet={wallpaperDark} media="(prefers-color-scheme: dark)" />
        <img
          src={wallpaperLight}
          alt=""
          width="2000"
          height="1379"
          className="absolute inset-0 size-full object-cover motion-safe:animate-wallpaper"
        />
      </picture>
      <div
        aria-hidden
        className="absolute inset-x-0 top-0 flex h-7 items-center justify-between bg-bar px-3 text-[13px] text-bar-fg backdrop-blur-xl backdrop-saturate-150"
      >
        <div className="flex gap-[17px]">
          <b>Hive</b>
          {["File", "Edit", "Selection", "View", "Go", "Run", "Terminal", "Window", "Help"].map(
            (menu) => (
              <span
                key={menu}
                className="-mx-1.5 rounded-[5px] px-1.5 transition-colors duration-100 hover:bg-bar-fg/10 max-sm:hidden"
              >
                {menu}
              </span>
            ),
          )}
        </div>
        <span className="tabular-nums">{clock}</span>
      </div>
      {/* Live obsidian + amber Hive IDE window preview */}
      <div className="absolute inset-x-0 top-[46px] bottom-[28px] mx-auto flex w-[92%] flex-col overflow-hidden rounded-[10px] border border-[#232730] bg-[#0d0e11] text-[11px] text-[#e6edf3] shadow-[0_24px_60px_rgb(0_0_0/0.6)] sm:w-[82%]">
        <div className="flex h-7 items-center justify-between border-b border-[#232730] bg-[#111317] px-3">
          <div className="flex items-center gap-1.5">
            <span className="size-2.5 rounded-full bg-[#ef4444]/80" />
            <span className="size-2.5 rounded-full bg-[#f59e0b]/80" />
            <span className="size-2.5 rounded-full bg-[#22c55e]/80" />
            <span className="ml-2 text-[10px] text-[#9aa4b2]">Hive — hive-ai-ide</span>
          </div>
          <span className="rounded bg-[#16191f] px-2 py-0.5 text-[10px] text-[#6b7280] ring-1 ring-[#232730]">
            Search files, commands, swarm…
          </span>
          <span className="text-[10px] text-[#f59e0b]">v1.152.0.4</span>
        </div>
        <div className="flex min-h-0 flex-1">
          <div className="hidden w-[160px] flex-col border-r border-[#232730] bg-[#111317] p-2 sm:flex">
            <div className="mb-1.5 text-[9px] font-semibold tracking-wider text-[#6b7280] uppercase">
              Explorer
            </div>
            <div className="space-y-1 text-[10px] text-[#9aa4b2]">
              <div className="flex items-center justify-between rounded bg-[#16191f] px-1.5 py-0.5 text-[#e6edf3]">
                <span>crates/hive-ai</span>
                <span className="text-[9px] text-[#f59e0b]">#01</span>
              </div>
              <div className="px-1.5">crates/hive-collab</div>
              <div className="px-1.5">crates/hive-ui</div>
              <div className="px-1.5 text-[#fbbf24]">.hive/memory/</div>
              <div className="pl-3 text-[#6b7280]">architecture.md</div>
            </div>
          </div>
          <div className="flex min-w-0 flex-1 flex-col bg-[#0d0e11]">
            <div className="flex h-7 items-center border-b border-[#232730] bg-[#111317] text-[10px]">
              <div className="flex h-full items-center border-t-2 border-t-[#f59e0b] bg-[#0d0e11] px-3 text-[#e6edf3]">
                hive_ai.rs
              </div>
              <div className="px-3 text-[#6b7280]">tools.rs</div>
              <div className="px-3 text-[#6b7280]">cli_bridge.rs</div>
            </div>
            <pre className="min-h-0 flex-1 overflow-hidden p-3 font-mono text-[10px]/relaxed text-[#9aa4b2]">
              <code>
                <span className="text-[#f59e0b]">pub enum</span>{" "}
                <span className="text-[#e6edf3]">AiProvider</span> {"{\n"}
                {"  "}OpenRouter,{"\n"}
                {"  "}OpenAiCompatible,{"\n"}
                {"  "}CliBridge, <span className="text-[#6b7280]">// agy CLI</span>{"\n"}
                {"}\n\n"}
                <span className="text-[#22c55e]">// 15 workspace tools + Turbo Mode</span>{"\n"}
                <span className="text-[#22c55e]">// Real-time ~30 fps SSE streaming</span>
              </code>
            </pre>
          </div>
          <div className="hidden w-[210px] flex-col border-l border-[#232730] bg-[#111317] p-2 md:flex">
            <div className="mb-2 grid grid-cols-3 gap-1 rounded bg-[#16191f] p-0.5 text-center text-[9px]">
              <span className="rounded py-0.5 text-[#9aa4b2]">Single</span>
              <span className="rounded bg-[#f59e0b] py-0.5 font-semibold text-[#0d0e11]">
                Swarm
              </span>
              <span className="rounded py-0.5 text-[#9aa4b2]">Graph</span>
            </div>
            <div className="rounded border border-[#232730] bg-[#16191f] p-2 text-[9px]">
              <div className="mb-1 flex items-center justify-between text-[#e6edf3]">
                <span>Swarm Dispatch</span>
                <span className="text-[#22c55e]">Live</span>
              </div>
              <div className="grid grid-cols-10 gap-1 pt-1">
                {Array.from({ length: 30 }).map((_, i) => (
                  <span
                    key={i}
                    className={`size-2 rounded-[2px] ${
                      i < 12 ? "bg-[#f59e0b]" : i < 20 ? "bg-[#22c55e]" : "bg-[#232730]"
                    }`}
                  />
                ))}
              </div>
            </div>
            <div className="mt-auto rounded border border-[#f59e0b]/60 bg-[#0d0e11] p-2 text-[9px] text-[#6b7280]">
              Ask Hive or dispatch swarm…
              <div className="mt-1.5 flex items-center justify-between">
                <span className="rounded border border-[#f59e0b]/50 bg-[#261e10] px-1.5 py-0.5 text-[#fbbf24]">
                  Loop ∞
                </span>
                <span className="rounded bg-[#f59e0b] px-2 py-0.5 font-semibold text-[#0d0e11]">
                  Send
                </span>
              </div>
            </div>
          </div>
        </div>
        <div className="flex h-5 items-center justify-between border-t border-[#232730] bg-[#111317] px-2.5 text-[9px] text-[#9aa4b2]">
          <div className="flex items-center gap-2">
            <span className="text-[#f59e0b]">12/60 Drones</span>
            <span>tokio-pool</span>
            <span className="text-[#22c55e]">OpenRouter: Connected</span>
          </div>
          <span>LAN: QUIC TLS 1.3</span>
        </div>
      </div>
      <Benchmark />
    </figure>
  );
}

// The prerendered page has no visitor clock: it shows Apple's 9:41 until hydration.
function useClock() {
  const [clock, setClock] = useState("Mon 9:41 AM");
  useEffect(() => {
    const tick = () => {
      const now = new Date();
      const day = now.toLocaleDateString("en-US", { weekday: "short" });
      const time = now.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" });
      setClock(`${day} ${time}`);
    };
    tick();
    const timer = setInterval(tick, 15_000);
    return () => clearInterval(timer);
  }, []);
  return clock;
}
// Every bar grows at the same speed, so the shorter time or memory finishes first.
const barSeconds = 1.4;

function Benchmark() {
  const panel = useRef<HTMLElement>(null);
  const [run, setRun] = useState(0);

  useEffect(() => {
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (!entry.isIntersecting) return;
        setRun(1);
        observer.disconnect();
      },
      { threshold: 0.6 },
    );
    observer.observe(panel.current!);
    return () => observer.disconnect();
  }, []);

  return (
    <figcaption
      ref={panel}
      className={`absolute right-[26px] bottom-[26px] w-[300px] overflow-hidden rounded-[14px] border-[0.5px] border-panel-line bg-panel text-[13px] text-panel-fg shadow-[0_20px_50px_rgb(0_0_0/0.22),0_2px_6px_rgb(0_0_0/0.08)] backdrop-blur-2xl backdrop-saturate-[1.8] max-sm:hidden ${run ? "motion-safe:animate-panel" : ""}`}
    >
      <p className="px-[15px] pt-[13px] text-[15px] font-semibold">Opening the VS Code source</p>
      <p className="px-[15px] text-[11.5px] text-panel-muted">VS Code 1.151.0, median of 5 runs</p>
      <div key={run}>
        {benchmark.map((metric) => (
          <dl key={metric.name} className="px-[15px] pt-[6px] pb-2">
            <dt className="mb-[5px] text-[11.5px] text-panel-muted">{metric.name}</dt>
            {metric.rows.map(([editor, value, label]) => {
              const share = value / metric.rows[1][1];
              const seconds = `${share * barSeconds}s`;
              return (
                <dd key={editor} className="flex items-center gap-2 text-xs/normal tabular-nums">
                  <span className="w-16 flex-none">{editor}</span>
                  <i
                    className={`block h-1.5 origin-left rounded-[3px] ${editor === "Hive" ? "bg-accent" : "bg-panel-muted/45"} ${run ? "motion-safe:animate-bar" : ""}`}
                    style={{ width: share * 130, animationDuration: seconds }}
                  />
                  <b
                    className={`ml-auto font-medium whitespace-nowrap ${run ? "motion-safe:animate-score" : ""}`}
                    style={{ animationDelay: `${0.35 + share * barSeconds}s` }}
                  >
                    {label}
                  </b>
                </dd>
              );
            })}
          </dl>
        ))}
      </div>
      <p className="flex justify-between border-t-[0.5px] border-panel-line px-[15px] py-2 text-panel-muted">
        <a
          href="https://github.com/v3nn7/Hive/releases/tag/v1.152.0.4"
          className="transition-colors duration-150 hover:text-panel-fg"
        >
          How it was measured
        </a>
        <button
          type="button"
          onClick={() => setRun(run + 1)}
          className="group/replay flex cursor-pointer items-center gap-1.5 transition-[color,scale] duration-150 hover:text-panel-fg active:scale-95"
        >
          <Icon
            name="refresh"
            className="size-3.5 transition-transform duration-500 ease-out-expo group-hover/replay:-rotate-180 group-active/replay:-rotate-360"
          />
          Replay
        </button>
      </p>
    </figcaption>
  );
}
