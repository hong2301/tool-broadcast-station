param([int]$Level, [string]$Screen = "all")
# Set monitor brightness (0-100). Output: {"code":0,"msg":"ok","result":{"screens":[...]}}
# Strategy: DDC/CI per physical monitor (external / desktop monitors, VCP 0x10);
#           if none respond, fall back to WMI WmiMonitorBrightnessMethods (laptop internal panel).
# A screen only counts as ok if the change can be read back (honest about DDC/CI not responding).
# Screen: "all" (default) | index "0","1",... | display name "DISPLAY2" / "\\.\DISPLAY2" | monitor name / hw code
$ErrorActionPreference = 'Continue'

$src = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public class DdcMon {
    public int Index;
    public string Device;
    public string Name;
    public string Code;
    public IntPtr Handle;
}

public class BsDdc {
    [StructLayout(LayoutKind.Sequential)] struct RECT { public int left, top, right, bottom; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct PI {
        public IntPtr h;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string d;
    }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct MI {
        public int cbSize; public RECT r1; public RECT r2; public uint flags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string szDevice;
    }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct DD {
        public int cb;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string DeviceName;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string DeviceString;
        public int StateFlags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string DeviceID;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string DeviceKey;
    }
    delegate bool Proc(IntPtr hMon, IntPtr hdc, ref RECT rc, IntPtr data);

    [DllImport("user32.dll")] static extern bool EnumDisplayMonitors(IntPtr hdc, IntPtr clip, Proc cb, IntPtr data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool GetMonitorInfo(IntPtr hMon, ref MI mi);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplayDevices(string dev, uint num, ref DD dd, uint flags);
    [DllImport("dxva2.dll", SetLastError = true)] static extern bool GetNumberOfPhysicalMonitorsFromHMONITOR(IntPtr hMon, out uint n);
    [DllImport("dxva2.dll", SetLastError = true)] static extern bool GetPhysicalMonitorsFromHMONITOR(IntPtr hMon, uint n, [Out] PI[] mons);
    [DllImport("dxva2.dll", SetLastError = true)] static extern bool DestroyPhysicalMonitor(IntPtr h);
    [DllImport("dxva2.dll", SetLastError = true)] static extern bool GetVCPFeatureAndVCPFeatureReply(IntPtr h, byte code, out uint type, out uint cur, out uint max);
    [DllImport("dxva2.dll", SetLastError = true)] static extern bool SetVCPFeature(IntPtr h, byte code, uint val);

    public static List<DdcMon> Mons = new List<DdcMon>();

    static string HwCode(string device) {
        if (string.IsNullOrEmpty(device)) return "";
        var dd = new DD(); dd.cb = Marshal.SizeOf(typeof(DD));
        if (!EnumDisplayDevices(device, 0, ref dd, 1)) return "";
        var id = dd.DeviceID ?? "";
        var parts = id.Split('#');
        return parts.Length >= 2 ? parts[1] : "";
    }

    public static void Refresh() {
        CloseAll();
        EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, (IntPtr hm, IntPtr hdc, ref RECT rc, IntPtr d) => {
            var mi = new MI(); mi.cbSize = Marshal.SizeOf(typeof(MI));
            string dev = "";
            if (GetMonitorInfo(hm, ref mi)) dev = mi.szDevice;
            string code = HwCode(dev);
            uint n = 0;
            if (GetNumberOfPhysicalMonitorsFromHMONITOR(hm, out n) && n > 0) {
                var pm = new PI[n];
                if (GetPhysicalMonitorsFromHMONITOR(hm, n, pm)) {
                    for (int i = 0; i < n; i++) {
                        Mons.Add(new DdcMon {
                            Index = Mons.Count, Device = dev, Name = pm[i].d, Code = code, Handle = pm[i].h
                        });
                    }
                }
            }
            return true;
        }, IntPtr.Zero);
    }

    public static void CloseAll() {
        for (int i = 0; i < Mons.Count; i++) {
            try { DestroyPhysicalMonitor(Mons[i].Handle); } catch {}
        }
        Mons.Clear();
    }

    public static bool Read(int idx, out int cur, out int max) {
        cur = 0; max = 0;
        uint type = 0, c = 0, mx = 0;
        bool ok = GetVCPFeatureAndVCPFeatureReply(Mons[idx].Handle, 0x10, out type, out c, out mx);
        if (ok) { cur = (int)c; max = (int)mx; }
        return ok;
    }

    public static int Set(int idx, int val) {
        if (SetVCPFeature(Mons[idx].Handle, 0x10, (uint)val)) return 0;
        int err = Marshal.GetLastWin32Error();
        return err != 0 ? err : -1;
    }
}
'@

function Out-Json($obj) {
    Write-Output ($obj | ConvertTo-Json -Depth 8 -Compress)
}

try {
    Add-Type -TypeDefinition $src -ErrorAction Stop
} catch {
    Out-Json @{ code = -1; msg = ("Add-Type failed: " + $_.Exception.Message); result = $null }
    exit 0
}

try {
    [BsDdc]::Refresh()
} catch {
    Out-Json @{ code = -1; msg = ("enumerate monitors failed: " + $_.Exception.Message); result = $null }
    exit 0
}

# Friendly names from WMI (hardware code -> name, e.g. XMI23C3 -> "Redmi Monitor")
$friendly = @{}
try {
    Get-CimInstance -Namespace root/wmi -ClassName WmiMonitorID -ErrorAction Stop | ForEach-Object {
        $parts = ($_.InstanceName -split '\\')
        if ($parts.Length -ge 2) {
            $nm = (($_.UserFriendlyName | Where-Object { $_ -ge 32 -and $_ -lt 65535 } | ForEach-Object { [char]$_ }) -join '').Trim()
            if ($nm) { $friendly[$parts[1]] = $nm }
        }
    }
} catch { }

$mons = [BsDdc]::Mons
function Get-Name($m) {
    if ($m.Code -and $friendly.ContainsKey($m.Code)) { return $friendly[$m.Code] }
    if ($m.Code) { return $m.Code }
    return $m.Name
}

$all = @()
for ($i = 0; $i -lt $mons.Count; $i++) {
    $c = 0; $m = 0
    $ok = $false
    try { $ok = [BsDdc]::Read($i, [ref]$c, [ref]$m) } catch { $ok = $false }
    $all += [ordered]@{
        index = $i
        device = $mons[$i].Device
        hw_code = $mons[$i].Code
        name = (Get-Name $mons[$i])
        controllable = [bool]$ok
        brightness = $(if ($ok) { $c } else { $null })
        max = $(if ($ok -and $m -gt 0) { $m } else { $null })
    }
}

$want = "$Screen".Trim()
$sel = @()
if ($want -eq "" -or $want -ieq "all") {
    for ($i = 0; $i -lt $mons.Count; $i++) { $sel += $i }
} else {
    for ($i = 0; $i -lt $mons.Count; $i++) {
        $dev = $mons[$i].Device
        $short = $dev -replace '^\\\\\.\\', ''
        $nm = Get-Name $mons[$i]
        if ($want -eq "$i" -or $want -ieq $dev -or $want -ieq $short -or $want -ieq $nm -or $want -ieq $mons[$i].Code) { $sel += $i }
    }
}

if ($sel.Count -eq 0) {
    Out-Json @{ code = 4; msg = "screen not found: $Screen"; result = @{ screens = $all } }
    [BsDdc]::CloseAll()
    exit 0
}

$applied = @()
$okCount = 0
foreach ($i in $sel) {
    $err = 1
    try { $err = [BsDdc]::Set($i, $Level) } catch { $err = 1 }
    Start-Sleep -Milliseconds 250
    $c = 0; $m = 0
    $ro = $false
    try { $ro = [BsDdc]::Read($i, [ref]$c, [ref]$m) } catch { $ro = $false }
    $okSet = ($err -eq 0 -and $ro)
    if ($okSet) { $okCount++ }
    $entry = [ordered]@{
        index = $i
        device = $mons[$i].Device
        name = (Get-Name $mons[$i])
        ok = $okSet
        brightness = $(if ($ro) { $c } else { $null })
    }
    if ($err -ne 0) {
        $entry.error = ("0x{0:X8}" -f ([int64]$err -band 0xFFFFFFFFL))
    } elseif (-not $ro) {
        $entry.error = "no DDC/CI response (read-back failed)"
    }
    $applied += $entry
}

[BsDdc]::CloseAll()

if ($okCount -gt 0) {
    $partial = ($okCount -lt $applied.Count)
    $msg = $(if ($partial) { "ok (partial: $okCount/$($applied.Count) screens)" } else { "ok" })
    Out-Json @{ code = 0; msg = $msg; result = @{ screens = $applied } }
    exit 0
}

# DDC 全部失败 → 试试 WMI（笔记本内置屏）
$wmiOk = $false
try {
    $wms = Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods -ErrorAction Stop
    foreach ($w in $wms) {
        Invoke-CimMethod -InputObject $w -MethodName WmiSetBrightness -Arguments @{ Timeout = 1; Brightness = [byte]$Level } -ErrorAction Stop | Out-Null
        $wmiOk = $true
    }
} catch { }

if ($wmiOk) {
    Out-Json @{ code = 0; msg = "ok (wmi internal display)"; result = @{ screens = $all; via = "wmi" } }
    exit 0
}

Out-Json @{ code = 2; msg = "no controllable screen: DDC/CI not responding and WMI unavailable (enable DDC/CI in monitor OSD?)"; result = @{ screens = $applied; all = $all } }
exit 0
