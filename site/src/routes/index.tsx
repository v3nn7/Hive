import { createFileRoute } from "@tanstack/react-router";
import { useState, type MouseEvent } from "react";

import mark from "../../../port/assets/icon.png";
import { Desktop } from "../desktop";
import { Footer } from "../footer";
import { Icon, RustMark } from "../icon";
import {
  architectureOf,
  downloadFor,
  latest,
  platformOf,
  repo,
  type Architecture,
  type Platform,
} from "../platform";
import { pageHead } from "../seo";

export const Route = createFileRoute("/")({
  head: () =>
    pageHead(
      "/",
      "Hive: Native AI Coding IDE in Rust",
      "Download Hive, a native Rust and GPUI AI coding IDE with OpenRouter, Antigravity CLI (agy), parallel Swarm drones, Memory Graph, and zero-cloud LAN collaboration.",
    ),
  component: Page,
});

// Each icon has its own move while the pointer is on its button.
const platforms = [
  {
    os: "macos",
    name: "macOS",
    icon: "apple",
    hover: "group-hover/download:motion-safe:animate-wiggle",
  },
  {
    os: "linux",
    name: "Linux",
    icon: "linux",
    hover: "group-hover/download:motion-safe:animate-hop",
  },
  {
    os: "windows",
    name: "Windows",
    icon: "windows",
    hover: "group-hover/download:motion-safe:animate-pop",
  },
] as const;
const rise = "motion-safe:animate-rise motion-reduce:animate-fade";

function Page() {
  const [choice, setChoice] = useState<Platform>();
  const [busy, setBusy] = useState(false);

  async function download(event: MouseEvent<HTMLAnchorElement>, os: Platform, arch?: Architecture) {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    try {
      if (!arch && os === platformOf(navigator.userAgent, navigator.maxTouchPoints)) {
        arch = await architectureOf(navigator);
      }
      if (!arch) {
        setChoice(os);
        return;
      }
      window.location.assign(await downloadFor(os, arch));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="mx-auto w-full max-w-[1148px] px-5 pb-20 text-base/tight [--indent:0px] sm:px-6 sm:pb-28 sm:[--indent:42px]">
      <header className={`ml-(--indent) w-fit pt-8 sm:pt-10 ${rise}`}>
        <img
          src={mark}
          alt=""
          width="256"
          height="256"
          className="-ml-1.5 size-16 max-w-none transition-transform duration-500 ease-out-expo hover:scale-105 hover:-rotate-6"
        />
      </header>

      <main>
        <section className="mt-7 ml-(--indent)">
          <h1
            className={`${rise} max-w-[460px] text-[22px]/[1.2] font-medium tracking-[-0.026em] [animation-delay:60ms]`}
          >
            Native AI coding IDE, built in{" "}
            <span className="group/rust inline-flex items-baseline gap-[0.2em] whitespace-nowrap text-rust">
              <RustMark className="size-[0.95em] self-center transition-transform duration-700 ease-out-expo group-hover/rust:rotate-90 motion-reduce:transition-none" />
              Rust
            </span>
          </h1>
          <p
            className={`${rise} mt-2 max-w-[460px] text-lg/[1.4] tracking-[-0.014em] text-muted [animation-delay:120ms]`}
          >
            Obsidian &amp; amber workspace powered by{" "}
            <b className="font-medium text-fg">OpenRouter &amp; agy CLI</b>, parallel{" "}
            <b className="font-medium text-fg">Swarm drones</b>, and{" "}
            <b className="font-medium text-fg">zero-cloud LAN collaboration</b>.
          </p>
          <p className={`${rise} mt-8 flex flex-wrap gap-2.5 [animation-delay:180ms]`}>
            {platforms.map((platform) => (
              <DownloadAction
                key={platform.os}
                platform={platform}
                onClick={(event) => download(event, platform.os)}
              />
            ))}
          </p>
          <div aria-live="polite" className="text-sm text-muted">
            {busy ? (
              <p className="mt-3">Checking GitHub for the latest release…</p>
            ) : (
              choice && (
                <p className="mt-3 flex flex-wrap items-center gap-3">
                  {platforms.find(({ os }) => os === choice)?.name}
                  {(["arm64", "x64"] as const).map((arch) => (
                    <a
                      key={arch}
                      href={latest}
                      className="text-fg underline underline-offset-3"
                      onClick={(event) => download(event, choice, arch)}
                    >
                      {choice === "macos"
                        ? arch === "arm64"
                          ? "Apple Silicon"
                          : "Intel"
                        : arch === "arm64"
                          ? "ARM64"
                          : "x64"}
                    </a>
                  ))}
                </p>
              )
            )}
          </div>
          <p
            className={`${rise} mt-4 text-xs/[1.35] tracking-[0.005em] text-subtle [animation-delay:240ms]`}
          >
            <a
              href={`${repo}#install-from-the-terminal`}
              className="text-fg/70 underline-offset-3 hover:underline"
            >
              Terminal commands
            </a>{" "}
            ·{" "}
            <a href={latest} className="text-fg/70 underline-offset-3 hover:underline">
              All downloads
            </a>{" "}
            · Free and open source, MPL-2.0. Extensions from Open VSX.
          </p>
        </section>

        <Desktop />

        <section className="mt-[38px] ml-(--indent) max-w-[620px] space-y-[19px] tracking-[-0.012em]">
          <p>
            Hive is a native Rust and GPUI coding IDE designed for single-agent planning and
            parallel swarm execution — with real-time token streaming, separate Single and Swarm
            model IDs, and an autonomous AFK Improve Loop.
          </p>
          <p>
            Includes 15 workspace-scoped tools (file read/write/replace/search, terminal, LSP
            diagnostics, git diff, memory notes, image generation, and orchestrator-only{" "}
            <code>spawn_drones</code>) guarded by Turbo Mode confirmation policies.
          </p>
          <p>
            Collaborate over local Wi-Fi with zero cloud via <code>hive-collab</code>: mDNS
            discovery, QUIC TLS 1.3, 6-digit PIN pairing, ~25 Hz live cursors, Follow Mode, and
            strict host-only OpenRouter API key isolation.
          </p>
        </section>
      </main>

      <Footer />
    </div>
  );
}

function DownloadAction({
  platform,
  onClick,
}: {
  platform: (typeof platforms)[number];
  onClick: (event: MouseEvent<HTMLAnchorElement>) => void;
}) {
  return (
    <a
      href={latest}
      onClick={onClick}
      data-os={platform.os}
      aria-label={`Download for ${platform.name}`}
      className="group/download flex h-10 items-center gap-2 rounded-xl px-4 text-[15px] font-medium whitespace-nowrap ring-1 ring-fg/15 transition-[background-color,box-shadow,opacity,scale] duration-150 ease-out ring-inset hover:bg-hover hover:ring-fg/25 active:scale-[0.97] detected:order-first detected:bg-primary detected:px-[18px] detected:text-on-primary detected:ring-0 detected:hover:bg-primary detected:hover:opacity-90"
    >
      <Icon
        name={platform.icon}
        className={`size-4 transition-transform duration-150 group-active/download:scale-85 in-detected:hidden ${platform.hover}`}
      />
      <Icon
        name="download"
        className="hidden size-4 transition-transform duration-150 group-active/download:scale-85 group-hover/download:motion-safe:animate-drop in-detected:inline-block"
      />
      <span>
        <span className="hidden in-detected:inline">Download for </span>
        {platform.name}
      </span>
    </a>
  );
}
