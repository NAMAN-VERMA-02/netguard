# Phase 0, test (c) helper. Started by run-admin-tests.ps1, not by hand.
# Opens a WFP *dynamic* session, blocks one program's outbound connections,
# then sleeps. When this process dies (even by force-kill), Windows must delete the block.
param([string]$Program, [string]$ReadyFile)

$src = @"
using System;
using System.Runtime.InteropServices;

public static class Wfp {
    [StructLayout(LayoutKind.Sequential)] struct DisplayData { public IntPtr name; public IntPtr description; }
    [StructLayout(LayoutKind.Sequential)] struct Value { public uint type; public ulong data; }   // FWP_VALUE0 / FWP_CONDITION_VALUE0
    [StructLayout(LayoutKind.Sequential)] struct Blob { public uint size; public IntPtr data; }
    [StructLayout(LayoutKind.Sequential)] struct Condition { public Guid fieldKey; public uint matchType; public Value value; }
    [StructLayout(LayoutKind.Sequential)] struct Action { public uint type; public Guid filterType; }
    [StructLayout(LayoutKind.Sequential)] struct Filter {
        public Guid filterKey; public DisplayData display; public uint flags; public IntPtr providerKey;
        public Blob providerData; public Guid layerKey; public Guid subLayerKey; public Value weight;
        public uint numConditions; public IntPtr conditions; public Action action;
        public ulong context0; public ulong context1; public IntPtr reserved; public ulong filterId; public Value effectiveWeight;
    }

    [DllImport("fwpuclnt.dll")] static extern uint FwpmEngineOpen0(IntPtr server, uint authn, IntPtr auth, IntPtr session, out IntPtr engine);
    [DllImport("fwpuclnt.dll", CharSet = CharSet.Unicode)] static extern uint FwpmGetAppIdFromFileName0(string file, out IntPtr appId);
    [DllImport("fwpuclnt.dll")] static extern uint FwpmFilterAdd0(IntPtr engine, ref Filter f, IntPtr sd, out ulong id);

    static readonly Guid AppIdField = new Guid("d78e1e87-8644-4ea5-9437-d809ecefc971"); // FWPM_CONDITION_ALE_APP_ID
    static readonly Guid ConnectV4  = new Guid("c38d57d1-05a7-4c33-904f-7fbceee60e82"); // FWPM_LAYER_ALE_AUTH_CONNECT_V4
    static readonly Guid ConnectV6  = new Guid("4a72393b-319f-44bc-84c3-ba54dcb3b6b4"); // FWPM_LAYER_ALE_AUTH_CONNECT_V6

    static void Check(uint rc, string what) { if (rc != 0) throw new Exception(what + " failed: 0x" + rc.ToString("X8")); }

    // Returns the engine handle; the caller must keep this process alive to keep the block.
    public static IntPtr Block(string program) {
        IntPtr session = Marshal.AllocHGlobal(72);              // FWPM_SESSION0 on x64
        for (int i = 0; i < 72; i++) Marshal.WriteByte(session, i, 0);
        Marshal.WriteInt32(session, 32, 1);                     // flags = FWPM_SESSION_FLAG_DYNAMIC
        IntPtr engine;
        Check(FwpmEngineOpen0(IntPtr.Zero, 10, IntPtr.Zero, session, out engine), "FwpmEngineOpen0");

        IntPtr appId;
        Check(FwpmGetAppIdFromFileName0(program, out appId), "FwpmGetAppIdFromFileName0");

        var cond = new Condition { fieldKey = AppIdField, matchType = 0, value = new Value { type = 12, data = (ulong)appId.ToInt64() } };
        IntPtr condPtr = Marshal.AllocHGlobal(Marshal.SizeOf(typeof(Condition)));
        Marshal.StructureToPtr(cond, condPtr, false);

        foreach (var layer in new[] { ConnectV4, ConnectV6 }) {
            var f = new Filter {
                display = new DisplayData { name = Marshal.StringToHGlobalUni("netguard-phase0-spike") },
                layerKey = layer, numConditions = 1, conditions = condPtr,
                action = new Action { type = 0x1001 }               // FWP_ACTION_BLOCK
            };
            ulong id;
            Check(FwpmFilterAdd0(engine, ref f, IntPtr.Zero, out id), "FwpmFilterAdd0");
        }
        return engine;
    }
}
"@

try {
    Add-Type -TypeDefinition $src
    $engine = [Wfp]::Block($Program)
    Set-Content $ReadyFile "READY"
    Start-Sleep -Seconds 300   # parent force-kills us long before this ends
} catch {
    Set-Content $ReadyFile ("ERROR " + $_.Exception.Message)
}
