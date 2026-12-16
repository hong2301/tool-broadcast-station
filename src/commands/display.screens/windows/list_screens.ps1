param()
# List screens (no side effects). Output: {"code":0,"msg":"ok","result":{"screens":[...]}}
# Windows: DDC/CI per physical monitor (VCP 0x10) + friendly name from WmiMonitorID;
#           if no DDC responds but WMI WmiMonitorBrightness exists (laptop internal panel),
#           mark screens controllable via wmi with its current brightness.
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
}
'@

function Out-Json($obj) {
    Write-Output ($obj | ConvertTo-Json -Depth 8 -Compress)
}

try {
    Add-Type -TypeDefinition $src -ErrorAction Stop
    [BsDdc]::Refresh()
} catch {
    Out-Json @{ code = -1; msg = ("enumerate monitors failed: " + $_.Exception.Message); result = $null }
    exit 0
}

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
$screens = @()
for ($i = 0; $i -lt $mons.Count; $i++) {
    $c = 0; $m = 0
    $ok = $false
    try { $ok = [BsDdc]::Read($i, [ref]$c, [ref]$m) } catch { $ok = $false }
    $name = $mons[$i].Name
    if ($mons[$i].Code -and $friendly.ContainsKey($mons[$i].Code)) { $name = $friendly[$mons[$i].Code] }
    elseif ($mons[$i].Code) { $name = $mons[$i].Code }
    $screens += [ordered]@{
        index = $i
        device = $mons[$i].Device
        hw_code = $mons[$i].Code
        name = $name
        controllable = [bool]$ok
        via = $(if ($ok) { "ddc" } else { $null })
        brightness = $(if ($ok) { $c } else { $null })
        max = $(if ($ok -and $m -gt 0) { $m } else { $null })
    }
}
[BsDdc]::CloseAll()

# WMI 内置屏：DDC 全不响应但 WmiMonitorBrightness 存在（笔记本内置屏）
$ddcOk = @($screens | Where-Object { $_.controllable }).Count
if ($ddcOk -eq 0 -and $screens.Count -gt 0) {
    $wmiBright = $null
    try {
        $wb = Get-CimInstance -Namespace root/wmi -ClassName WmiMonitorBrightness -ErrorAction Stop
        if ($wb) { $wmiBright = [int](@($wb)[0].CurrentBrightness) }
    } catch { }
    if ($null -ne $wmiBright) {
        foreach ($s in $screens) {
            $s.controllable = $true
            $s.via = "wmi"
            $s.brightness = $wmiBright
            $s.max = 100
        }
    }
}

Out-Json @{ code = 0; msg = "ok"; result = @{ screens = $screens } }
exit 0
