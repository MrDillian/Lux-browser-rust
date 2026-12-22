# Lux 0.4 • Windows memory and lifecycle test

[Sample data](summary.csv) · [Memory chart](summary.svg) · [Test driver](../tools/stress.py) · [Profiler](../profile-lux-ram.ps1)

## Method

The baseline is Lux 0.3 at `3a0255f`. The updated build is Lux 0.4 at `f99f4da`. Both ran concurrently as separate optimized Windows processes with fresh, distinct profile roots. The harness used temporary copies under target. The test driver and loopback server are absent from the shipped executable.

Each hidden window first had to complete its real toolbar IPC handshake. After a 60-second warm-up, a timer posted actions to each Tao UI thread. Each build performed five 120-second cycles. Every cycle began at Home, opened ten actual HTTP pages at three-second intervals, held them open, then closed them in reverse order between seconds 50 and 59. Each page came from the same loopback server and included a test ad image. Both applications spent the remainder of each cycle at Home. The test checked the tab count and the return value of each action and compared the requested URLs to the fixture server log.

This exercises WebView creation, HTTP requests, the filter, layout and disposal. The driver invokes browser actions directly after the handshake. It does not automate the user's input devices. Separate tests cover toolbar message construction, rejection and replay, cleanup after partial registration, and download history bounds.

## Interpreting the numbers

The profiler sampled both process trees every five seconds. Each row in summary.csv aggregates the host and its WebView2 descendants by root PID. The MB fields use 1,048,576 bytes per unit. Private resident memory is the private working set. Private committed memory includes pages that need not be resident. The summed working set can double-count shared pages. Dedicated GPU memory is outside these figures.

Loaded medians use seconds 30–49 of each cycle, when all ten fixture pages are present. Idle medians use the last 15 seconds of each cycle, starting at second 105. The chart excludes both members of a sample pair if the profiler could not read a process during that snapshot. Missing private resident values are never counted as zero.

## Review and verification scope

DeepSeek reviewed the proposed toolbar message boundary. The checks cover a fresh controller-specific capability, exact source, startup handshake, command limits, sequence validation, restricted navigation and a nonce-based content policy. Antigravity reviewed the COM lifecycle plan. The checks cover rollback on partial setup, reentrancy, STA destruction order, menu-specific registration ownership and bounded transfer history. Both conversations were design reviews. Neither reviewer received the repository, user data or profile files.

The test exercises the normal registration and close path. The unit test simulates reverse cleanup with a failing removal. The real COM methods return status codes, and Lux records a generic diagnostic on removal failure. Absence of a diagnostic alone cannot prove all runtime allocations were freed.

## Reproduce

From the repository root with Windows x64, PowerShell 7, Python 3.11+, Cargo and the baseline commit available locally, run

```powershell
python tools/stress.py
$run = Get-ChildItem target -Directory -Filter 'stress-20*' | Sort-Object Name -Descending | Select-Object -First 1
python tools/summarize_stress.py $run.FullName
python tools/stress_chart.py (Join-Path $run.FullName 'summary.csv')
```

Allow time for compilation, warm-up and the full ten-minute run. Use one harness at a time. The driver checks source anchors before building. Keep Python assertions enabled. Logs under target include temporary browser profiles and should remain private. Compare the same display state across builds. Hidden windows and lightweight local pages are useful for repeatability but do not represent a foreground streaming or download session.
