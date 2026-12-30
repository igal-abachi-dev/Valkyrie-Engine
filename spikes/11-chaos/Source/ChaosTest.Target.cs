using UnrealBuildTool;

public class ChaosTestTarget : TargetRules
{
    public ChaosTestTarget(TargetInfo Target) : base(Target)
    {
        Type = TargetType.Game;
        DefaultBuildSettings = BuildSettingsVersion.Latest;
        IncludeOrderVersion = EngineIncludeOrderVersion.Latest;
        ExtraModuleNames.Add("ChaosTest");
    }
}
