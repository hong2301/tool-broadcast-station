param([int]$Level)
$Level = [Math]::Max(0, [Math]::Min(100, $Level))
$code = @'
using System;
using System.Runtime.InteropServices;
[Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioEndpointVolume {
    int f0(); int f1(); int f2(); int f3();
    int SetMasterVolumeLevelScalar(float fLevel, Guid pguidEventContext);
    int f5();
    int GetMasterVolumeLevelScalar(out float pfLevel);
    int f7(); int f8(); int f9(); int f10();
    int SetMute(bool bMute, Guid pguidEventContext);
    int GetMute(out bool pbMute);
}
[Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice {
    int Activate(ref Guid id, int clsCtx, IntPtr activationParams, [MarshalAs(UnmanagedType.IUnknown)] out object a);
}
[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator {
    int f0();
    int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice endpoint);
}
[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
class MMDeviceEnumeratorComObject { }
public class BsAudio {
    static IAudioEndpointVolume Vol() {
        var enumerator = new MMDeviceEnumeratorComObject() as IMMDeviceEnumerator;
        IMMDevice dev = null;
        Marshal.ThrowExceptionForHR(enumerator.GetDefaultAudioEndpoint(0, 1, out dev));
        var epvid = typeof(IAudioEndpointVolume).GUID;
        object o = null;
        Marshal.ThrowExceptionForHR(dev.Activate(ref epvid, 23, IntPtr.Zero, out o));
        return o as IAudioEndpointVolume;
    }
    public static void Set(float v) {
        Marshal.ThrowExceptionForHR(Vol().SetMasterVolumeLevelScalar(v, Guid.Empty));
    }
    public static float Get() {
        float v;
        Marshal.ThrowExceptionForHR(Vol().GetMasterVolumeLevelScalar(out v));
        return v;
    }
}
'@
Add-Type -TypeDefinition $code
[BsAudio]::Set($Level / 100.0)
Write-Output ('{"code":0,"msg":"ok","result":{"volume":' + $Level + '}}')
