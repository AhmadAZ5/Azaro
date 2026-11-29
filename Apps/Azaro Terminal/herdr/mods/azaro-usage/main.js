import { View } from "gpui-kit";
import { h_flex } from "gpui-base";
import { div } from "gpui-kit";
import { exec, theme, checking, window } from "herdr";
import { parseTypeperf, parseNvidia, formatUsage } from "./parse.js";

// Each reading starts new processes, and nvidia-smi may keep the laptop GPU awake
const EVERY_MS = 5000;

async function read(cmd, args, parse) {
  try {
    return parse((await exec(cmd, args, { timeout: 8000 })).stdout);
  } catch {
    return null;
  }
}

export default class Usage extends View {
  init(_props, cx) {
    this.parts = ["Reading usage"];
    if (checking()) return;
    cx.timer.every(EVERY_MS, (cx) => this.refresh(cx));
    this.refresh(cx);
  }

  refresh(cx) {
    // Mod timers keep running while the window is hidden
    if (this.busy || window()?.visible === false) return;
    this.busy = true;
    cx.spawn(async (cx) => {
      // Total RAM never changes, so PowerShell (slow to start) runs until it answers once
      this.totalMb ||= await read(
        "powershell",
        ["-NoProfile", "-Command", "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory"],
        (out) => Number(out.trim()) / 1048576 || null,
      );
      const [sys, nv] = await Promise.all([
        read("typeperf", ["-sc", "2","\\Processor(_Total)\\% Processor Time", "\\Memory\\Available MBytes"], parseTypeperf),
        read("nvidia-smi", ["--query-gpu=utilization.gpu,memory.used,memory.total", "--format=csv,noheader,nounits"], parseNvidia),
      ]);
      this.parts = formatUsage(sys, this.totalMb, nv);
      this.busy = false;
      cx.notify();
    });
  }

  render() {
    const t = theme();
    return h_flex().size_full().bg(t.surface).px(10).gap(16).items_center().text_size(12)
      .children(this.parts.map((p) => div().text_color(t.muted).child(p)));
  }
}
