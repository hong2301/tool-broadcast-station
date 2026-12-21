param([string]$Op = "list", [string]$Screen = "all")
# 背光控制（真正关闭/打开显示背光，不依赖 display.brightness / display.lamp）
#   op=list            列出屏幕 + 当前是否已关闭背光（稳定屏幕单位/序号）
#   op=off [screen]    关闭选中屏幕背光；无 screen=全部
#   op=on  [screen]    打开选中屏幕背光；无 screen=全部
# Windows：
#   多屏机器（sun）逐屏用 ChangeDisplaySettingsEx 把对应显示输出设为 0x0（显示器无信号→自动关背光），
#   不靠系统休眠所以键鼠/DeskFlow 输入不会唤醒；on 用保存的原 DEVMODE 恢复该屏（不改亮度/屏幕灯命令）。
#   单屏机器（comet 内置屏）用 SC_MONITORPOWER 兜底。
$ErrorActionPreference = 'Continue'

$src = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Threading;

public class BlMon {
    public int Index;
    public string Device;
    public string HwCode;
    public string MonId;
    public string PhysicalName;
}

public class BlNative {
    [StructLayout(LayoutKind.Sequential)] struct RECT { public int left, top, right, bottom; }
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
    [StructLayout(LayoutKind.Sequential)] struct LASTINPUTINFO {
        public uint cbSize;
        public uint dwTime;
    }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Ansi)]
    struct DEVMODE {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmDeviceName;
        public short dmSpecVersion;
        public short dmDriverVersion;
        public short dmSize;
        public short dmDriverExtra;
        public int dmFields;
        public int dmPositionX;
        public int dmPositionY;
        public int dmDisplayOrientation;
        public int dmDisplayFixedOutput;
        public short dmColor;
        public short dmDuplex;
        public short dmYResolution;
        public short dmTTOption;
        public short dmCollate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmFormName;
        public short dmLogPixels;
        public int dmBitsPerPel;
        public int dmPelsWidth;
        public int dmPelsHeight;
        public int dmDisplayFlags;
        public int dmDisplayFrequency;
        public int dmICMMethod;
        public int dmICMIntent;
        public int dmMediaType;
        public int dmDitherType;
        public int dmReserved1;
        public int dmReserved2;
        public int dmPanningWidth;
        public int dmPanningHeight;
    }
    delegate bool EnumProc(IntPtr hMon, IntPtr hdc, ref RECT rc, IntPtr data);

    [DllImport("user32.dll")] static extern bool EnumDisplayMonitors(IntPtr hdc, IntPtr clip, EnumProc cb, IntPtr data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool GetMonitorInfo(IntPtr hMon, ref MI mi);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplayDevices(string dev, uint num, ref DD dd, uint flags);
    [DllImport("user32.dll", SetLastError = true)] static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam, uint fuFlags, uint uTimeout, out IntPtr lpdwResult);
    [DllImport("user32.dll")] static extern void mouse_event(uint dwFlags, int dx, int dy, uint dwData, UIntPtr dwExtraInfo);
    [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LASTINPUTINFO plii);
    [DllImport("user32.dll", CharSet = CharSet.Ansi, SetLastError = true, EntryPoint = "EnumDisplaySettingsExA")]
    static extern bool EnumDisplaySettingsEx(string dev, int mode, ref DEVMODE dm, uint flags);
    [DllImport("user32.dll", CharSet = CharSet.Ansi, SetLastError = true, EntryPoint = "ChangeDisplaySettingsExA")]
    static extern int ChangeDisplaySettingsEx(string dev, ref DEVMODE dm, IntPtr hwnd, uint flags, IntPtr lParam);
    [DllImport("kernel32.dll")] static extern uint SetThreadExecutionState(uint esFlags);
    [DllImport("user32.dll", SetLastError = true)]
    static extern int SetDisplayConfig(uint numPathArrayElements, IntPtr pathArray, uint numModeInfoArrayElements, IntPtr modeInfoArray, uint flags);

    [StructLayout(LayoutKind.Sequential)] struct LUID { public uint LowPart; public int HighPart; }
    [StructLayout(LayoutKind.Sequential)] struct RATIONAL { public uint Num, Den; }
    [StructLayout(LayoutKind.Sequential)] struct QSRC { public LUID adapterId; public uint id; public uint modeInfoIdx; public uint statusFlags; }
    [StructLayout(LayoutKind.Sequential)] struct QTGT { public LUID adapterId; public uint id; public uint modeInfoIdx; public uint outputTechnology; public uint rotation; public uint scaling; public RATIONAL refreshRate; public uint scanLineOrdering; public int targetAvailable; public uint statusFlags; }
    [StructLayout(LayoutKind.Sequential)] struct QPATH { public QSRC sourceInfo; public QTGT targetInfo; public uint flags; }
    [StructLayout(LayoutKind.Sequential)] struct QHDR { public int type; public uint size; public LUID adapterId; public uint id; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct QSRCNAME { public QHDR hdr; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string name; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct QTGTNAME { public QHDR hdr; public uint flags; public uint outputTechnology; public ushort edidMfg; public ushort edidProd; public uint connector; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)] public string friendly; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string monPath; }

    [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint flags, out uint np, out uint nm);
    [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint flags, ref uint np, [Out] QPATH[] paths, ref uint nm, [In, Out] byte[] modes, IntPtr currentTopologyId);
    [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(ref QSRCNAME info);
    [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(ref QTGTNAME info);

    public static List<BlMon> Mons = new List<BlMon>();

    static void Ids(string device, out string hw, out string mon) {
        hw = ""; mon = "";
        if (string.IsNullOrEmpty(device)) return;
        var dd = new DD(); dd.cb = Marshal.SizeOf(typeof(DD));
        if (!EnumDisplayDevices(device, 0, ref dd, 1)) return;
        string id = dd.DeviceID ?? "";
        int cut = id.IndexOf("#{");
        if (cut >= 0) id = id.Substring(0, cut);
        id = id.Replace("\\\\?\\", "").TrimStart('\\');
        mon = id;
        var parts = id.Split('#');
        if (parts.Length >= 2) hw = parts[1];
    }

    public static void Refresh() {
        Mons.Clear();
        // 用 DisplayConfig 把活动 GDI 输出（\\.\DISPLAYn）和物理显示器 monPath 绑定；
        // 不再用 EnumDisplayDevices(device, 0) 猜，避免只剩一块屏时映射到另一块 EDID。
        uint np = 0, nm = 0;
        if (GetDisplayConfigBufferSizes(2, out np, out nm) != 0 || np == 0) return;
        var paths = new QPATH[np];
        var modes = new byte[Math.Max(nm, 1u) * 64];
        uint np2 = np, nm2 = nm;
        if (QueryDisplayConfig(2, ref np2, paths, ref nm2, modes, IntPtr.Zero) != 0) return;
        for (int i = 0; i < np2; i++) {
            var p = paths[i];
            if ((p.flags & 1) == 0) continue;
            var sn = new QSRCNAME();
            sn.hdr.type = 1; sn.hdr.size = (uint)Marshal.SizeOf(typeof(QSRCNAME));
            sn.hdr.adapterId = p.sourceInfo.adapterId; sn.hdr.id = p.sourceInfo.id;
            if (DisplayConfigGetDeviceInfo(ref sn) != 0 || string.IsNullOrEmpty(sn.name)) continue;
            string hw = "", mon = "";
            var tn = new QTGTNAME();
            tn.hdr.type = 2; tn.hdr.size = (uint)Marshal.SizeOf(typeof(QTGTNAME));
            tn.hdr.adapterId = p.targetInfo.adapterId; tn.hdr.id = p.targetInfo.id;
            if (DisplayConfigGetDeviceInfo(ref tn) == 0) {
                mon = tn.monPath ?? "";
                int cut = mon.IndexOf("#{");
                if (cut >= 0) mon = mon.Substring(0, cut);
                mon = mon.Replace("\\\\?\\", "").TrimStart('\\');
                var parts = mon.Split('#');
                if (parts.Length >= 2) hw = parts[1];
            }
            if (mon == "") Ids(sn.name, out hw, out mon);
            Mons.Add(new BlMon {
                Index = Mons.Count, Device = sn.name, HwCode = hw, MonId = mon, PhysicalName = "Generic PnP Monitor"
            });
        }
    }

    static string ToB64(DEVMODE dm) {
        int sz = Marshal.SizeOf(typeof(DEVMODE));
        IntPtr p = Marshal.AllocHGlobal(sz);
        try {
            Marshal.StructureToPtr(dm, p, false);
            byte[] b = new byte[sz];
            Marshal.Copy(p, b, 0, sz);
            return Convert.ToBase64String(b);
        } finally { Marshal.FreeHGlobal(p); }
    }

    public static int DisableDisplay(string device, out string savedB64) {
        savedB64 = "";
        var dm = new DEVMODE();
        dm.dmSize = (short)Marshal.SizeOf(typeof(DEVMODE));
        if (!EnumDisplaySettingsEx(device, -1, ref dm, 0)) return -1000;
        savedB64 = ToB64(dm);
        dm.dmPelsWidth = 0;
        dm.dmPelsHeight = 0;
        dm.dmPositionX = 0;
        dm.dmPositionY = 0;
        dm.dmFields = 0x20 | 0x80000 | 0x100000; // DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT
        return ChangeDisplaySettingsEx(device, ref dm, IntPtr.Zero, 0x1, IntPtr.Zero); // CDS_UPDATEREGISTRY
    }

    public static int RestoreDisplay(string device, string savedB64) {
        if (string.IsNullOrEmpty(savedB64)) return -1001;
        byte[] bytes = Convert.FromBase64String(savedB64);
        int sz = Marshal.SizeOf(typeof(DEVMODE));
        if (bytes.Length < sz) return -1002;
        IntPtr p = Marshal.AllocHGlobal(sz);
        try {
            Marshal.Copy(bytes, 0, p, sz);
            var dm = (DEVMODE)Marshal.PtrToStructure(p, typeof(DEVMODE));
            int r = ChangeDisplaySettingsEx(device, ref dm, IntPtr.Zero, 0x1, IntPtr.Zero);
            if (r == 0) return 0;
            // 原位置（往往是被禁用的主屏 0,0）已被当前屏占用 → 放到当前虚拟桌面最右侧再试
            int right = 0;
            EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, (IntPtr hm, IntPtr hdc, ref RECT rc, IntPtr d) => {
                if (rc.right > right) right = rc.right;
                return true;
            }, IntPtr.Zero);
            var dm2 = dm;
            dm2.dmPositionX = right;
            dm2.dmPositionY = 0;
            dm2.dmFields |= 0x20; // DM_POSITION
            return ChangeDisplaySettingsEx(device, ref dm2, IntPtr.Zero, 0x1, IntPtr.Zero);
        } catch { return -1003; } finally { Marshal.FreeHGlobal(p); }
    }

    public static int EnableExtendedDesktop() {
        // SDC_TOPOLOGY_EXTEND(0x4) | SDC_APPLY(0x80)：重新枚举并启用所有已连接的显示器（扩展桌面）
        return SetDisplayConfig(0, IntPtr.Zero, 0, IntPtr.Zero, 0x4 | 0x80);
    }

    public static uint LastInputTick() {
        var li = new LASTINPUTINFO();
        li.cbSize = (uint)Marshal.SizeOf(typeof(LASTINPUTINFO));
        GetLastInputInfo(ref li);
        return li.dwTime;
    }

    public static void DisplayOff() {
        IntPtr r;
        SendMessageTimeout(new IntPtr(0xffff), 0x0112, new IntPtr(0xF170), new IntPtr(2), 0x0002, 2000, out r);
    }

    public static void DisplayOn() {
        // 不再发 SC_MONITORPOWER -1：部分 Windows/驱动会先瞬亮一下又被系统按旧空闲计时重新熄灭，
        // 等后面的鼠标输入才真正唤醒，表现为“亮→灭→亮”。直接用鼠标微动 + 显示需求断言唤醒并重置空闲计时。
        SetThreadExecutionState(0x80000002); // ES_CONTINUOUS | ES_DISPLAY_REQUIRED
        mouse_event(0x0001, 1, 0, 0, UIntPtr.Zero);
        Thread.Sleep(100);
        mouse_event(0x0001, -1, 0, 0, UIntPtr.Zero);
        Thread.Sleep(150);
        mouse_event(0x0001, 1, 0, 0, UIntPtr.Zero);
        Thread.Sleep(80);
        mouse_event(0x0001, -1, 0, 0, UIntPtr.Zero);
        Thread.Sleep(150);
        SetThreadExecutionState(0x80000000); // ES_CONTINUOUS（释放显示需求）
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
    [BlNative]::Refresh()
} catch {
    Out-Json @{ code = -1; msg = ("enumerate monitors failed: " + $_.Exception.Message); result = $null }
    exit 0
}

# 状态文件 <config_dir>/backlight_state.json（<config>/tools/display.backlight/windows -> 上三级）
$configDir = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
if ($env:BROADCAST_BACKLIGHT_STATE) { $statePath = $env:BROADCAST_BACKLIGHT_STATE }
else { $statePath = Join-Path $configDir 'backlight_state.json' }

function Read-State {
    try {
        if (Test-Path $statePath) {
            return (Get-Content -Raw -Encoding UTF8 $statePath | ConvertFrom-Json)
        }
    } catch { }
    return $null
}
function Save-State($rows, [bool]$sysOff, [uint32]$inTick) {
    try {
        $dir = Split-Path -Parent $statePath
        if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
        $obj = [ordered]@{
            version = 2
            screens = @($rows)
            system_off = $sysOff
            input_tick = $inTick
            updated_at = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
        }
        $json = $obj | ConvertTo-Json -Depth 8 -Compress
        [IO.File]::WriteAllText($statePath, $json, (New-Object System.Text.UTF8Encoding($false)))
    } catch { }
}

# 屏幕友好名 + 稳定显示器实例 ID（WMI）
$friendly = @{}
$monIdByHw = @{}
try {
    Get-CimInstance -Namespace root/wmi -ClassName WmiMonitorID -ErrorAction Stop | ForEach-Object {
        $parts = ($_.InstanceName -split '\\')
        if ($parts.Length -ge 2) {
            $hw = $parts[1]
            $nm = (($_.UserFriendlyName | Where-Object { $_ -ge 32 -and $_ -lt 65535 } | ForEach-Object { [char]$_ }) -join '').Trim()
            if ($nm) { $friendly[$hw] = $nm }
            if ($parts.Length -ge 3) {
                $uid = ($parts[2] -replace '_\d+$', '')
                if ($uid) { $monIdByHw[$hw.ToUpperInvariant()] = ("DISPLAY#$hw#$uid").ToUpperInvariant() }
            }
        }
    }
} catch { }
function Norm-Id($s) { return ([string]$s).ToUpperInvariant() }

function Get-DisplayName($hw) {
    if ($hw -and $friendly.ContainsKey($hw)) { return $friendly[$hw] }
    if ($hw) { return $hw }
    return "Display"
}

$mons = [BlNative]::Mons
$activeCount = $mons.Count
$activeByDev = @{}
for ($i = 0; $i -lt $mons.Count; $i++) { $activeByDev[$mons[$i].Device] = $mons[$i] }

$st = Read-State
$sysOff = $false
$inputTick = [uint32]0
if ($st) {
    if ($null -ne $st.system_off) { $sysOff = [bool]$st.system_off }
    if ($null -ne $st.input_tick) { $inputTick = [uint32]$st.input_tick }
}

$rows = @()
if ($st -and $st.screens) {
    foreach ($r in @($st.screens)) {
        if (-not $r) { continue }
        $method = [string]$r.method
        if ($method -eq "ddc") { $method = "display" }   # 旧版 DDC 断电记录迁移为显示输出控制
        $rawId = [string]$r.id
        $hw = [string]$r.hw_code
        # 旧状态修复：id 是稳定的 hw_code（如 HKC2716），hw_code/name 曾被错写成另一块屏
        $cand = $rawId -replace '#\d+$', ''
        if ($cand -and $monIdByHw.ContainsKey($cand.ToUpperInvariant())) { $hw = $cand }
        $monId = [string]$r.mon_id
        if (-not $monId -and $hw) {
            $u = $hw.ToUpperInvariant()
            if ($monIdByHw.ContainsKey($u)) { $monId = $monIdByHw[$u] }
        }
        if (-not $hw -and $monId) {
            $mp = $monId -split '#'
            if ($mp.Length -ge 2) { $hw = $mp[1] }
        }
        $sid = $rawId
        if (-not $sid) { $sid = $hw }
        if (-not $sid) { $sid = $monId }
        $nm = Get-DisplayName $hw
        $rows += [ordered]@{
            id = $sid
            mon_id = $monId
            index = [int]$r.index
            device = [string]$r.device
            hw_code = $hw
            name = $(if ($nm) { $nm } else { [string]$r.name })
            method = $method
            off = [bool]$r.off
            saved_mode = [string]$r.saved_mode
            physical = [string]$r.physical
        }
    }
}

function Find-Active($row) {
    $mid = Norm-Id $row.mon_id
    if ($mid) {
        foreach ($m in $mons) {
            if ((Norm-Id $m.MonId) -eq $mid) { return $m }
        }
    }
    $hw = Norm-Id $row.hw_code
    if ($hw) {
        foreach ($m in $mons) {
            if ((Norm-Id $m.MonId) -eq '' -and (Norm-Id $m.HwCode) -eq $hw) { return $m }
        }
    }
    return $null
}

$usedMon = @{}
$nowTick = [BlNative]::LastInputTick()
foreach ($row in $rows) {
    $m = Find-Active $row
    if ($m) {
        if ($m.MonId) { $usedMon[(Norm-Id $m.MonId)] = $true }
        $row.device = $m.Device
        if ($m.MonId) { $row.mon_id = $m.MonId }
        if ($m.HwCode) { $row.hw_code = $m.HwCode }
        $row.physical = $m.PhysicalName
        $nm = Get-DisplayName $row.hw_code
        if ($nm) { $row.name = $nm }
        if ($row.method -eq "system") {
            $eff = $sysOff -and ([uint32]$nowTick -eq [uint32]$inputTick)
            $row.off = [bool]$eff
            if ($sysOff -and -not $eff) { $sysOff = $false }
        } else {
            # 输出恢复/仍活动 → 视为已打开
            $row.off = $false
            $row.saved_mode = ""
        }
    } else {
        if ($row.method -eq "display") {
            $row.off = $true
        }
    }
}

$nextIdx = 0
if ($rows.Count -gt 0) {
    $maxIdx = ($rows | ForEach-Object { [int]$_.index } | Measure-Object -Maximum).Maximum
    $nextIdx = [int]$maxIdx + 1
}
foreach ($m in $mons) {
    if ($m.MonId -and $usedMon.ContainsKey((Norm-Id $m.MonId))) { continue }
    $hw = $m.HwCode
    $method = "display"
    if ($activeCount -eq 1) { $method = "system" }
    $baseId = $(if ($hw) { $hw } elseif ($m.MonId) { $m.MonId } else { $m.Device })
    $sid = $baseId
    $suffix = 2
    while ($true) {
        $dup = $false
        foreach ($r in $rows) { if ([string]$r.id -eq $sid) { $dup = $true; break } }
        if (-not $dup) { break }
        $sid = "$baseId#$suffix"
        $suffix++
    }
    $rows += [ordered]@{
        id = $sid
        mon_id = [string]$m.MonId
        index = $nextIdx
        device = $m.Device
        hw_code = $hw
        name = (Get-DisplayName $hw)
        method = $method
        off = $false
        saved_mode = ""
        physical = $m.PhysicalName
    }
    $nextIdx++
}

$wantOp = "$Op".Trim().ToLower()
if ($wantOp -eq "") { $wantOp = "list" }
if ($wantOp -ne "list" -and $wantOp -ne "on" -and $wantOp -ne "off") {
    Out-Json @{ code = 2; msg = "bad op (list|on|off)"; result = $null }
    exit 0
}

function List-Out($rows) {
    $out = @()
    foreach ($r in $rows) {
        $out += [ordered]@{
            id = [string]$r.id
            index = [int]$r.index
            device = [string]$r.device
            hw_code = [string]$r.hw_code
            name = [string]$r.name
            method = [string]$r.method
            off = [bool]$r.off
            backlight_off = [bool]$r.off
        }
    }
    return ,$out
}

if ($wantOp -eq "list") {
    Save-State $rows $sysOff $inputTick
    $listOut = List-Out $rows
    $allOff = $true
    foreach ($s in $listOut) { if (-not $s.off) { $allOff = $false; break } }
    Out-Json @{ code = 0; msg = "ok"; result = @{ op = "list"; screens = @($listOut); all_off = [bool]$allOff } }
    exit 0
}

# 解析 screen 选择
$want = "$Screen".Trim()
$sel = @()
if ($want -eq "" -or $want -ieq "all") {
    $sel = @($rows)
} else {
    foreach ($part in ($want -split ',')) {
        $t = $part.Trim()
        if ($t -eq "") { continue }
        foreach ($r in $rows) {
            $short = ([string]$r.device) -replace '^\\\\\.\\', ''
            if ($t -eq ([string]$r.id) -or $t -eq ([string]$r.index) -or $t -ieq ([string]$r.device) -or $t -ieq $short -or
                $t -ieq ([string]$r.hw_code) -or $t -ieq ([string]$r.name)) {
                if ($sel -notcontains $r) { $sel += $r }
            }
        }
    }
}
if ($sel.Count -eq 0) {
    $listOut = List-Out $rows
    Out-Json @{ code = 4; msg = "screen not found: $Screen"; result = @{ screens = @($listOut) } }
    exit 0
}

if ($wantOp -eq "off") {
    $out = @()
    $okCount = 0
    foreach ($r in $sel) {
        $ok = $false
        $entry = [ordered]@{ id = [string]$r.id; index = [int]$r.index; device = [string]$r.device; name = [string]$r.name; method = [string]$r.method; off = $true }
        if ($r.method -eq "system") {
            $tick = [BlNative]::LastInputTick()
            try { [BlNative]::DisplayOff() } catch { }
            Start-Sleep -Milliseconds 250
            $sysOff = $true; $inputTick = $tick; $r.off = $true
            $ok = $true
        } else {
            $m = Find-Active $r
            if (-not $m) {
                # 已经处于关闭状态
                $r.off = $true; $ok = $true
            } else {
                $saved = ""
                $res = [BlNative]::DisableDisplay($m.Device, [ref]$saved)
                if ($res -eq 0) {
                    $ok = $true; $r.off = $true; $r.saved_mode = $saved; $r.device = $m.Device
                } else {
                    # 只剩最后一块活动屏时 Windows 可能不允许禁用 → 退回系统显示断电兜底
                    $tick = [BlNative]::LastInputTick()
                    try { [BlNative]::DisplayOff() } catch { }
                    Start-Sleep -Milliseconds 200
                    $sysOff = $true; $inputTick = $tick; $r.off = $true
                    $entry.method = "system"
                    $entry.note = "last active display: fallback to system display off (res=$res)"
                    $ok = $true
                }
            }
        }
        $entry.ok = $ok
        $entry.off = [bool]$r.off
        if ($ok) { $okCount++ }
        $out += $entry
    }
    Save-State $rows $sysOff $inputTick
    $msg = $(if ($okCount -eq $sel.Count) { "ok" } else { "partial: $okCount/$($sel.Count) screens" })
    Out-Json @{ code = 0; msg = $msg; result = @{ op = "off"; screens = @($out) } }
    exit 0
}

# on：打开背光
$out = @()
$okCount = 0
$needWake = $false
foreach ($r in $sel) {
    $ok = $false
    $entry = [ordered]@{ id = [string]$r.id; index = [int]$r.index; device = [string]$r.device; name = [string]$r.name; method = [string]$r.method; off = $false }
    if ($r.method -eq "system") {
        $needWake = $true
        $r.off = $false; $ok = $true
    } else {
        $m = Find-Active $r
        if ($m) {
            $ok = $true; $r.off = $false
        } elseif ($r.saved_mode) {
            $res = [BlNative]::RestoreDisplay([string]$r.device, [string]$r.saved_mode)
            if ($res -eq 0) {
                $ok = $true; $r.off = $false; $r.saved_mode = ""
                $activeByDev[[string]$r.device] = $true
            } else {
                $res2 = [BlNative]::EnableExtendedDesktop()
                if ($res2 -eq 0) {
                    $ok = $true; $r.off = $false; $r.saved_mode = ""
                    $entry.note = "restored via extend desktop (ChangeDisplaySettingsEx=$res)"
                } else {
                    $entry.error = "restore failed ($res); SetDisplayConfig extend failed ($res2)"
                }
            }
        } else {
            # 没有保存模式（当时是最后一块屏被系统兜底关掉/被 DDC 丢过）：重新枚举启用所有显示器
            $res2 = [BlNative]::EnableExtendedDesktop()
            if ($res2 -eq 0) {
                $ok = $true; $r.off = $false; $r.saved_mode = ""
                $entry.note = "restored via extend desktop"
            } else {
                $entry.error = "no saved display mode; SetDisplayConfig extend failed ($res2)"
            }
        }
    }
    $entry.ok = $ok
    $entry.off = [bool]$r.off
    if ($ok) { $okCount++ }
    $out += $entry
}
if ($needWake -or $sysOff) {
    try { [BlNative]::DisplayOn() } catch { }
    Start-Sleep -Milliseconds 450
    $sysOff = $false
    $inputTick = [BlNative]::LastInputTick()
}
Save-State $rows $sysOff $inputTick
$msg = $(if ($okCount -eq $sel.Count) { "ok" } else { "partial: $okCount/$($sel.Count) screens" })
Out-Json @{ code = 0; msg = $msg; result = @{ op = "on"; screens = @($out) } }
exit 0
