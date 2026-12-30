#pragma once

#include "Commandlets/Commandlet.h"
#include "ChaosBenchCommandlet.generated.h"

/** Runs the physics spike's scenes on Unreal's Chaos solver, without a window. */
UCLASS()
class UChaosBenchCommandlet : public UCommandlet
{
    GENERATED_BODY()

public:
    virtual int32 Main(const FString& Params) override;
};
