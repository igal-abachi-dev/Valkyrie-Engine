using UnrealBuildTool;

public class ChaosTestEditorTarget : TargetRules
{
    public ChaosTestEditorTarget(TargetInfo Target) : base(Target)
    {
        Type = TargetType.Editor;
        DefaultBuildSettings = BuildSettingsVersion.Latest;
        IncludeOrderVersion = EngineIncludeOrderVersion.Latest;
        ExtraModuleNames.Add("ChaosTest");
    }
}
