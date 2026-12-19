/**
 * Portable Linux process-tree PSS memory monitor and AWS Lambda memory-tier
 * watchdog harness using `/proc`.
 */

import { round2 } from "./stats.ts";

const textDecoder = new TextDecoder("utf-8", { fatal: false });
const PPID_RE = /^PPid:\s+(\d+)/m;
const VM_RSS_RE = /^VmRSS:\s+(\d+)\s+kB/m;
const VM_HWM_RE = /^VmHWM:\s+(\d+)\s+kB/m;
const PSS_RE = /^Pss:\s+(\d+)\s+kB/m;
const NUMERIC_DIR_RE = /^\d+$/;

async function readProcFile(path: string): Promise<string | null> {
  try {
    return await Deno.readTextFile(path);
  } catch {
    return null;
  }
}

async function getProcessTreePids(rootPid: number): Promise<number[]> {
  const childrenByParent = new Map<number, number[]>();
  const statusReads: Promise<void>[] = [];

  try {
    for await (const entry of Deno.readDir("/proc")) {
      if (!entry.isDirectory || !NUMERIC_DIR_RE.test(entry.name)) {
        continue;
      }
      const pid = Number.parseInt(entry.name, 10);
      statusReads.push(
        readProcFile(`/proc/${pid}/status`).then((statusText) => {
          if (!statusText) {
            return;
          }
          const match = PPID_RE.exec(statusText);
          if (!match) {
            return;
          }
          const ppid = Number.parseInt(match[1], 10);
          let list = childrenByParent.get(ppid);
          if (!list) {
            list = [];
            childrenByParent.set(ppid, list);
          }
          list.push(pid);
        }),
      );
    }
  } catch {
    return [rootPid];
  }

  await Promise.all(statusReads);

  const result: number[] = [];
  const seen = new Set<number>();
  const queue: number[] = [rootPid];
  while (queue.length > 0) {
    const current = queue.shift()!;
    if (seen.has(current)) {
      continue;
    }
    seen.add(current);
    result.push(current);
    const children = childrenByParent.get(current);
    if (children) {
      for (const child of children) {
        if (!seen.has(child)) {
          queue.push(child);
        }
      }
    }
  }
  return result;
}

async function readPidPssKb(pid: number): Promise<number> {
  const smapsText = await readProcFile(`/proc/${pid}/smaps_rollup`);
  if (smapsText) {
    const pssMatch = PSS_RE.exec(smapsText);
    if (pssMatch) {
      return Number.parseInt(pssMatch[1], 10);
    }
  }

  const statusText = await readProcFile(`/proc/${pid}/status`);
  if (statusText) {
    const rssMatch = VM_RSS_RE.exec(statusText);
    if (rssMatch) {
      return Number.parseInt(rssMatch[1], 10);
    }
  }

  return 0;
}

/**
 * Walks `/proc` to find `rootPid` and all its descendant processes, summing
 * `Pss:` from `/proc/<pid>/smaps_rollup` (falling back to `VmRSS:` if needed).
 */
export async function measureProcessTreePssKb(
  rootPid: number,
): Promise<number> {
  const pids = await getProcessTreePids(rootPid);
  const values = await Promise.all(pids.map((pid) => readPidPssKb(pid)));
  let totalKb = 0;
  for (const kb of values) {
    totalKb += kb;
  }
  return totalKb;
}

/**
 * Reads the peak resident memory (`VmHWM`) of the current process in MiB.
 */
export async function readSelfVmHwmMb(): Promise<number> {
  const statusText = await readProcFile("/proc/self/status");
  if (!statusText) {
    return 0;
  }
  const match = VM_HWM_RE.exec(statusText);
  if (!match) {
    return 0;
  }
  return round2(Number.parseInt(match[1], 10) / 1024);
}

async function killProcessTree(rootPid: number): Promise<void> {
  const pids = await getProcessTreePids(rootPid);
  // Kill deepest descendants first, then root.
  for (let i = pids.length - 1; i >= 0; i--) {
    try {
      Deno.kill(pids[i], "SIGKILL");
    } catch {
      // Process already exited.
    }
  }
}

async function readAllBytes(
  stream: ReadableStream<Uint8Array>,
): Promise<Uint8Array> {
  const reader = stream.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  try {
    while (true) {
      const { value, done } = await reader.read();
      if (done) {
        break;
      }
      chunks.push(value);
      total += value.byteLength;
    }
  } catch {
    // Stream aborted when process was killed.
  } finally {
    reader.releaseLock();
  }
  const combined = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    combined.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return combined;
}

export interface MonitoredSubprocessOptions {
  readonly memoryLimitMb?: number;
  readonly cpuCores?: string;
  readonly env?: Record<string, string>;
  readonly timeoutMs?: number;
}

export interface MonitoredSubprocessResult {
  readonly code: number;
  readonly stdout: string;
  readonly stderr: string;
  readonly wallMs: number;
  readonly peakPssMb: number;
  readonly oomKilled: boolean;
}

/**
 * Spawns a subprocess (optionally CPU-pinned via `taskset -c`), polls total
 * process-tree PSS every 5 ms, and kills the entire tree if `memoryLimitMb`
 * or `timeoutMs` is exceeded.
 */
export async function runMonitoredSubprocess(
  cmd: string[],
  opts: MonitoredSubprocessOptions = {},
): Promise<MonitoredSubprocessResult> {
  if (cmd.length === 0) {
    throw new Error("runMonitoredSubprocess requires a non-empty command.");
  }

  const effectiveCmd = opts.cpuCores
    ? ["taskset", "-c", opts.cpuCores, ...cmd]
    : cmd;
  const timeoutMs = opts.timeoutMs ?? 60_000;

  const t0 = performance.now();
  const child = new Deno.Command(effectiveCmd[0], {
    args: effectiveCmd.slice(1),
    env: opts.env,
    stdin: "null",
    stdout: "piped",
    stderr: "piped",
  }).spawn();

  const stdoutPromise = readAllBytes(child.stdout);
  const stderrPromise = readAllBytes(child.stderr);

  let done = false;
  let oomKilled = false;
  let peakPssKb = 0;
  let exitCode = -1;

  const statusPromise = child.status.then((status) => {
    done = true;
    exitCode = status.code;
  }).catch(() => {
    done = true;
  });

  const pollLoop = (async () => {
    while (!done) {
      const pssKb = await measureProcessTreePssKb(child.pid);
      if (pssKb > peakPssKb) {
        peakPssKb = pssKb;
      }
      if (
        opts.memoryLimitMb !== undefined &&
        pssKb / 1024 > opts.memoryLimitMb
      ) {
        oomKilled = true;
        await killProcessTree(child.pid);
        break;
      }
      if (performance.now() - t0 > timeoutMs) {
        await killProcessTree(child.pid);
        break;
      }
      await new Promise<void>((resolve) => setTimeout(resolve, 5));
    }
  })();

  await statusPromise;
  done = true;
  await pollLoop;

  const wallMs = performance.now() - t0;
  const [stdoutBytes, stderrBytes] = await Promise.all([
    stdoutPromise,
    stderrPromise,
  ]);

  return {
    code: exitCode,
    stdout: textDecoder.decode(stdoutBytes),
    stderr: textDecoder.decode(stderrBytes),
    wallMs: round2(wallMs),
    peakPssMb: round2(peakPssKb / 1024),
    oomKilled,
  };
}
