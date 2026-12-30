// The scenes of spikes/02-physics (accuracy.rs, dynamics.rs, scene.rs) on Chaos,
// used the ordinary way: components in a UWorld that is ticked at 60 Hz.
// Scene coordinates are metres with y up; Unreal is centimetres with z up.
#include "ChaosBenchCommandlet.h"

#include "Components/BoxComponent.h"
#include "Components/CapsuleComponent.h"
#include "Components/SphereComponent.h"
#include "Engine/Engine.h"
#include "Engine/World.h"
#include "HAL/IConsoleManager.h"
#include "GameFramework/WorldSettings.h"
#include "Misc/FileHelper.h"
#include "Misc/Parse.h"
#include "Modules/ModuleManager.h"
#include "PhysicalMaterials/PhysicalMaterial.h"
#include "PhysicsEngine/PhysicsConstraintComponent.h"
#include "PhysicsEngine/PhysicsSettings.h"

IMPLEMENT_PRIMARY_GAME_MODULE(FDefaultGameModuleImpl, ChaosTest, "ChaosTest");

namespace
{
constexpr float Dt = 1.0f / 60.0f;
constexpr double G = 9.81;

FString OutPath;
void Line(const FString& Text)
{
    FFileHelper::SaveStringToFile(Text + LINE_TERMINATOR, *OutPath, FFileHelper::EEncodingOptions::ForceAnsi,
                                  &IFileManager::Get(), FILEWRITE_Append);
}
void Report(const TCHAR* Test, const FString& Value) { Line(FString::Printf(TEXT("chaos   %-36s %s"), Test, *Value)); }

FVector ToUe(const FVector& P) { return FVector(P.X, P.Z, P.Y) * 100.0; }
FVector FromUe(const FVector& P) { return FVector(P.X, P.Z, P.Y) / 100.0; }

struct FDesc
{
    int Shape = 0;   // 0 box, 1 sphere, 2 capsule
    int Motion = 0;  // 0 static, 1 kinematic, 2 dynamic
    FVector Half = FVector(0.5);
    FVector Pos = FVector::ZeroVector;
    FVector Vel = FVector::ZeroVector;
    FVector AngVel = FVector::ZeroVector;
    double TiltDeg = 0.0;  // rotation about the scene's z axis
};

FDesc Ball(double R, FVector Pos) { FDesc D; D.Shape = 1; D.Motion = 2; D.Half = FVector(R, 0, 0); D.Pos = Pos; return D; }
FDesc Cube(FVector Half, FVector Pos) { FDesc D; D.Motion = 2; D.Half = Half; D.Pos = Pos; return D; }
FDesc Fixed(FVector Half, FVector Pos) { FDesc D; D.Half = Half; D.Pos = Pos; return D; }
FDesc Floor() { return Fixed(FVector(500, 1, 500), FVector(0, -1, 0)); }

struct FOptions
{
    double Friction = 0.5;
    double Restitution = 0.0;
    bool bGravity = true;
    bool bCcd = false;
};

struct FScene
{
    UWorld* World = nullptr;
    UPhysicalMaterial* Material = nullptr;
    AActor* Owner = nullptr;
    TArray<UPrimitiveComponent*> Bodies;
    TArray<UPhysicsConstraintComponent*> Welds;
    TArray<FDesc> Descs;
    FOptions Options;
    double LastTickMs = 0.0;

    FScene(const TArray<FDesc>& InDescs, const FOptions& InOptions) : Descs(InDescs), Options(InOptions)
    {
        World = UWorld::CreateWorld(EWorldType::Game, false);
        FWorldContext& Context = GEngine->CreateNewWorldContext(EWorldType::Game);
        Context.SetCurrentWorld(World);
        World->GetWorldSettings()->bWorldGravitySet = true;
        World->GetWorldSettings()->WorldGravityZ = -981.0f;
        World->InitializeActorsForPlay(FURL());
        World->BeginPlay();

        Material = NewObject<UPhysicalMaterial>();
        Material->Friction = Options.Friction;
        Material->StaticFriction = Options.Friction;
        Material->Restitution = Options.Restitution;
        Material->AddToRoot();

        Owner = World->SpawnActor<AActor>();
        USceneComponent* Root = NewObject<USceneComponent>(Owner);
        Owner->SetRootComponent(Root);
        Root->RegisterComponent();
        for (const FDesc& D : Descs) { Add(D); }
    }

    ~FScene()
    {
        Material->RemoveFromRoot();
        GEngine->DestroyWorldContext(World);
        World->DestroyWorld(false);
        CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS);
    }

    void Add(const FDesc& D)
    {
        UPrimitiveComponent* C = nullptr;
        double Mass = 0.0;
        if (D.Shape == 1)
        {
            USphereComponent* S = NewObject<USphereComponent>(Owner);
            S->InitSphereRadius(D.Half.X * 100.0);
            Mass = 4.0 / 3.0 * PI * FMath::Cube(D.Half.X) * 1000.0;
            C = S;
        }
        else if (D.Shape == 2)
        {
            UCapsuleComponent* S = NewObject<UCapsuleComponent>(Owner);
            S->InitCapsuleSize(D.Half.X * 100.0, (D.Half.Y + D.Half.X) * 100.0);
            Mass = (PI * D.Half.X * D.Half.X * 2.0 * D.Half.Y + 4.0 / 3.0 * PI * FMath::Cube(D.Half.X)) * 1000.0;
            C = S;
        }
        else
        {
            UBoxComponent* S = NewObject<UBoxComponent>(Owner);
            S->InitBoxExtent(ToUe(D.Half));
            Mass = 8.0 * D.Half.X * D.Half.Y * D.Half.Z * 1000.0;
            C = S;
        }
        C->SetMobility(D.Motion == 0 ? EComponentMobility::Static : EComponentMobility::Movable);
        C->SetCollisionProfileName(TEXT("PhysicsActor"));
        C->SetPhysMaterialOverride(Material);
        C->BodyInstance.bUseCCD = Options.bCcd && D.Motion == 2;
        C->BodyInstance.SleepFamily = ESleepFamily::Custom;
        C->BodyInstance.CustomSleepThresholdMultiplier = 0.0f;
        C->BodyInstance.LinearDamping = 0.0f;
        C->BodyInstance.AngularDamping = 0.0f;
        C->SetWorldLocationAndRotation(ToUe(D.Pos), FQuat(FVector(0, 1, 0), FMath::DegreesToRadians(D.TiltDeg)));
        C->RegisterComponent();
        if (D.Motion == 2)
        {
            C->SetSimulatePhysics(true);
            C->SetMassOverrideInKg(NAME_None, Mass, true);
            C->SetEnableGravity(Options.bGravity);
            C->SetPhysicsLinearVelocity(ToUe(D.Vel));
            C->SetPhysicsAngularVelocityInRadians(FVector(D.AngVel.X, D.AngVel.Z, D.AngVel.Y));
        }
        Bodies.Add(C);
    }

    /** A joint between two bodies, or between a body and the world when B < 0. */
    UPhysicsConstraintComponent* Joint(int A, int B, FVector At, bool bLockRotation)
    {
        UPhysicsConstraintComponent* J = NewObject<UPhysicsConstraintComponent>(Owner);
        J->SetWorldLocation(ToUe(At));
        J->RegisterComponent();
        const EAngularConstraintMotion Angular = bLockRotation ? ACM_Locked : ACM_Free;
        J->SetLinearXLimit(LCM_Locked, 0.0f);
        J->SetLinearYLimit(LCM_Locked, 0.0f);
        J->SetLinearZLimit(LCM_Locked, 0.0f);
        J->SetAngularSwing1Limit(Angular, 0.0f);
        J->SetAngularSwing2Limit(Angular, 0.0f);
        J->SetAngularTwistLimit(Angular, 0.0f);
        J->SetDisableCollision(false);
        J->SetConstrainedComponents(Bodies[A], NAME_None, B < 0 ? nullptr : Bodies[B], NAME_None);
        return J;
    }

    void Weld(int A, int B) { Welds.Add(Joint(A, B, (Descs[A].Pos + Descs[B].Pos) * 0.5, true)); }

    /** Breaks welds whose force (newtons) is over the limit; returns how many. */
    int BreakWelds(double Newtons)
    {
        int Count = 0;
        for (UPhysicsConstraintComponent*& J : Welds)
        {
            if (!J) { continue; }
            FVector Linear, Angular;
            J->GetConstraintForce(Linear, Angular);
            // Chaos reports the impulse of the last step (kg cm/s): over Dt, then to newtons.
            if (Linear.Size() / Dt / 100.0 > Newtons)
            {
                J->BreakConstraint();
                J = nullptr;
                ++Count;
            }
        }
        return Count;
    }

    void Step(int Ticks = 1)
    {
        for (int I = 0; I < Ticks; ++I)
        {
            const double Start = FPlatformTime::Seconds();
            World->Tick(LEVELTICK_All, Dt);
            LastTickMs = (FPlatformTime::Seconds() - Start) * 1000.0;
            ++GFrameCounter;
        }
    }

    FVector Pos(int I) const { return FromUe(Bodies[I]->GetComponentLocation()); }
    FVector Vel(int I) const { return FromUe(Bodies[I]->GetPhysicsLinearVelocity()); }
    FVector AngVel(int I) const
    {
        const FVector W = Bodies[I]->GetPhysicsAngularVelocityInRadians();
        return FVector(W.X, W.Z, W.Y);
    }
    void SetVelocity(int I, FVector V) { Bodies[I]->SetPhysicsLinearVelocity(ToUe(V)); }
    uint64 Hash() const
    {
        uint64 H = 0xCBF29CE484222325ull;
        for (const UPrimitiveComponent* C : Bodies)
        {
            const FVector P = C->GetComponentLocation();
            for (int K = 0; K < 3; ++K)
            {
                const float F = float(P[K]);
                uint32 Bits;
                FMemory::Memcpy(&Bits, &F, 4);
                H = (H ^ Bits) * 0x100000001B3ull;
            }
        }
        return H;
    }
};

double Pct(double Measured, double Truth) { return (Measured - Truth) / Truth * 100.0; }

void Accuracy(bool bCcdAll)
{
    FOptions Base;
    Base.bCcd = bCcdAll;
    {
        FScene S({Ball(0.5, FVector(0, 100, 0))}, Base);
        S.Step(120);
        Report(TEXT("free fall 2 s, distance error"), FString::Printf(TEXT("%+.3f %%"), Pct(100.0 - S.Pos(0).Y, G * 2.0)));
    }
    // Slope: the floor and box are tilted, which is the same physics as tilting gravity.
    for (double Deg : {20.0, 35.0})
    {
        const double Sn = FMath::Sin(FMath::DegreesToRadians(Deg)), Cs = FMath::Cos(FMath::DegreesToRadians(Deg));
        const FVector Down(Cs, -Sn, 0), Normal(Sn, Cs, 0);  // down-slope and surface normal
        FDesc Box = Cube(FVector(0.5, 0.25, 0.5), Normal * 0.25);
        FDesc Ground = Fixed(FVector(100, 1, 100), Normal * -1.0);
        Box.TiltDeg = Ground.TiltDeg = Deg;
        FScene S({Box, Ground}, Base);
        S.Step(120);
        const double Slid = FVector::DotProduct(S.Pos(0) - Box.Pos, Down);
        if (Deg < 26.6) { Report(TEXT("slope 20 deg, creep (truth 0 m)"), FString::Printf(TEXT("%.4f m"), Slid)); }
        else
        {
            const double Truth = 0.5 * G * (Sn - 0.5 * Cs) * 4.0;
            Report(TEXT("slope 35 deg, slide distance error"), FString::Printf(TEXT("%+.2f %%"), Pct(Slid, Truth)));
        }
    }
    {
        FOptions O = Base;
        O.Restitution = 0.8;
        FScene S({Ball(0.5, FVector(0, 5.5, 0)), Floor()}, O);
        bool bHit = false;
        double Peak = 0.0;
        for (int T = 0; T < 240; ++T)
        {
            S.Step();
            bHit |= S.Vel(0).Y > 0.0;
            if (bHit) { Peak = FMath::Max(Peak, S.Pos(0).Y - 0.5); }
        }
        Report(TEXT("bounce height e=0.8 error"), FString::Printf(TEXT("%+.1f %%"), Pct(Peak, 3.2)));
    }
    {
        const double Sn = FMath::Sin(FMath::DegreesToRadians(10.0)), Cs = FMath::Cos(FMath::DegreesToRadians(10.0));
        FScene S({Ball(0.1, FVector(2.0 * Sn, 5.0 - 2.0 * Cs, 0))}, Base);
        S.Joint(0, -1, FVector(0, 5, 0), false);
        double LastX = S.Pos(0).X, LateAmp = 0.0, Stretch = 0.0;
        TArray<double> Crossings;
        for (int T = 1; T <= 3600; ++T)
        {
            S.Step();
            const FVector P = S.Pos(0);
            if (LastX > 0.0 && P.X <= 0.0) { Crossings.Add((T - 1 + LastX / (LastX - P.X)) * Dt); }
            LastX = P.X;
            Stretch = FMath::Max(Stretch, FMath::Abs(FMath::Sqrt(P.X * P.X + (P.Y - 5.0) * (P.Y - 5.0)) - 2.0));
            if (T > 3300) { LateAmp = FMath::Max(LateAmp, FMath::Abs(P.X)); }
        }
        if (Crossings.Num() > 1)
        {
            const double Period = (Crossings.Last() - Crossings[0]) / (Crossings.Num() - 1);
            const double Truth = 2.0 * PI * FMath::Sqrt(2.0 / G) * (1.0 + FMath::Square(FMath::DegreesToRadians(10.0)) / 16.0);
            Report(TEXT("pendulum period error"), FString::Printf(TEXT("%+.3f %%"), Pct(Period, Truth)));
        }
        else { Report(TEXT("pendulum period error"), TEXT("stopped swinging")); }
        Report(TEXT("pendulum amplitude after 60 s"), FString::Printf(TEXT("%.1f %% of start"), LateAmp / (2.0 * Sn) * 100.0));
        Report(TEXT("pendulum rod stretch, worst"), FString::Printf(TEXT("%.5f m"), Stretch));
    }
    {
        FOptions O = Base;
        O.Restitution = 1.0;
        O.Friction = 0.0;
        O.bGravity = false;
        FDesc A = Ball(0.25, FVector(-3, 0, 0));
        A.Vel = FVector(5, 0, 0);
        FScene S({A, Ball(0.5, FVector::ZeroVector)}, O);
        S.Step(120);
        const double Va = S.Vel(0).X, Vb = S.Vel(1).X;
        Report(TEXT("collision 1:8, momentum error"), FString::Printf(TEXT("%+.3f %%"), Pct(Va + 8.0 * Vb, 5.0)));
        Report(TEXT("collision 1:8, energy kept (100%)"), FString::Printf(TEXT("%.1f %%"), (Va * Va + 8.0 * Vb * Vb) / 25.0 * 100.0));
    }
    {
        TArray<FDesc> D;
        for (int I = 0; I < 20; ++I) { D.Add(Cube(FVector(0.5), FVector(0, 0.5 + I, 0))); }
        D.Add(Floor());
        FScene S(D, Base);
        S.Step(600);
        const FVector Top = S.Pos(19);
        Report(TEXT("stack of 20: top sag / drift"),
               FString::Printf(TEXT("%.4f m / %.4f m"), 19.5 - Top.Y, FMath::Sqrt(Top.X * Top.X + Top.Z * Top.Z)));
    }
    {
        const double Big = 0.2 * FMath::Pow(100.0, 1.0 / 3.0);
        FScene S({Cube(FVector(0.2), FVector(0, 0.2, 0)), Cube(FVector(Big), FVector(0, 0.4 + Big, 0)), Floor()}, Base);
        S.Step(600);
        Report(TEXT("100:1 load, sink into light box"),
               FString::Printf(TEXT("%.4f m (box is 0.4 m)"), FMath::Max(0.4 + Big - S.Pos(1).Y, 0.0)));
    }
    for (double Speed : {30.0, 100.0, 300.0})
    {
        FOptions O = Base;
        O.bGravity = false;
        FDesc A = Ball(0.1, FVector(-10, 2, 0));
        A.Vel = FVector(Speed, 0, 0);
        FScene S({A, Fixed(FVector(0.05, 4, 4), FVector(0, 2, 0))}, O);
        S.Step(60);
        Report(*FString::Printf(TEXT("ball at %.0f m/s vs 10 cm wall"), Speed), S.Pos(0).X > 0.0 ? TEXT("PASSES THROUGH") : TEXT("stopped"));
    }
    {
        TArray<FDesc> D;
        for (int I = 0; I < 8; ++I) { D.Add(Ball(0.1, FVector(I - 3.5, 210.0 + I * 0.065, 0))); }
        D.Add(Fixed(FVector(8, 0.01, 4), FVector(0, 10, 0)));
        FScene S(D, Base);
        S.Step(480);
        int Through = 0;
        for (int I = 0; I < 8; ++I) { Through += S.Pos(I).Y < 10.0; }
        Report(TEXT("balls dropped 200 m onto 2 cm plate"), FString::Printf(TEXT("%d of 8 pass through"), Through));
    }
    {
        FScene S({Fixed(FVector(0.5), FVector(0, 10, 0)), Cube(FVector(0.5), FVector(0, 8.5, 0))}, Base);
        S.Weld(0, 1);
        S.Step(240);
        FString Reading = TEXT("below 0.25 x the weight");
        for (double F : {4.0, 2.0, 1.2, 0.8, 0.5, 0.25})
        {
            if (S.BreakWelds(9810.0 * F) > 0) { Reading = FString::Printf(TEXT("above %g x the weight"), F); break; }
        }
        Report(TEXT("weld holding 1,000 kg, reported force"), Reading);
    }
    {
        const FVector H(0.1, 0.3, 0.6);
        FDesc B = Cube(H, FVector::ZeroVector);
        B.AngVel = FVector(0.05, 8.0, 0.05);
        FOptions O = Base;
        O.bGravity = false;
        FScene S({B}, O);
        const double M = 1000.0 * 8.0 * H.X * H.Y * H.Z;
        const FVector I(M / 3.0 * (H.Y * H.Y + H.Z * H.Z), M / 3.0 * (H.X * H.X + H.Z * H.Z), M / 3.0 * (H.X * H.X + H.Y * H.Y));
        auto Measure = [&](double& L, double& E)
        {
            // Measured in Unreal's own axes, then matched to the scene's inertia order.
            const FVector W = S.Bodies[0]->GetComponentQuat().UnrotateVector(S.Bodies[0]->GetPhysicsAngularVelocityInRadians());
            const FVector Local(W.X, W.Z, W.Y);
            L = (I * Local).Size();
            E = 0.5 * FVector::DotProduct(I * Local, Local);
        };
        double L0, E0, WorstL = 0.0, WorstE = 0.0;
        Measure(L0, E0);
        for (int T = 0; T < 600; ++T)
        {
            S.Step();
            double L, E;
            Measure(L, E);
            WorstL = FMath::Max(WorstL, FMath::Abs(L / L0 - 1.0));
            WorstE = FMath::Max(WorstE, FMath::Abs(E / E0 - 1.0));
        }
        Report(TEXT("tumbling box (default), L drift"), FString::Printf(TEXT("%.2f %% (energy %.2f %%)"), WorstL * 100.0, WorstE * 100.0));
    }
}

void Destruction()
{
    constexpr int Wall = 12, High = 15;
    TArray<FIntPoint> Ring;
    for (int X = 0; X < Wall; ++X) { Ring.Add({X, 0}); }
    for (int Z = 1; Z < Wall; ++Z) { Ring.Add({Wall - 1, Z}); }
    for (int X = Wall - 2; X >= 0; --X) { Ring.Add({X, Wall - 1}); }
    for (int Z = Wall - 2; Z >= 1; --Z) { Ring.Add({0, Z}); }

    TArray<FDesc> D;
    for (int Y = 0; Y < High; ++Y)
    {
        for (const FIntPoint& P : Ring) { D.Add(Cube(FVector(0.5, 0.25, 0.5), FVector(P.X, 0.25 + 0.5 * Y, P.Y))); }
    }
    const int Bricks = D.Num(), BallId = Bricks;
    D.Add(Ball(2.0, FVector(5.5, 2.1, -30.0)));
    D.Add(Fixed(FVector(100, 1, 100), FVector(0, -1, 0)));

    FScene S(D, FOptions());
    const int N = Ring.Num();
    for (int Y = 0; Y < High; ++Y)
    {
        for (int K = 0; K < N; ++K)
        {
            S.Weld(Y * N + K, Y * N + (K + 1) % N);
            if (Y + 1 < High) { S.Weld(Y * N + K, (Y + 1) * N + K); }
        }
    }
    int AtRest = 0, Broken = 0;
    double TotalMs = 0.0;
    for (int Tick = 0; Tick < 900; ++Tick)
    {
        if (Tick == 180) { AtRest = Broken; S.SetVelocity(BallId, FVector(0, 2, 40)); }
        if (Tick < 180) { S.SetVelocity(BallId, FVector::ZeroVector); }
        S.Step();
        const double Start = FPlatformTime::Seconds();
        if (Tick >= 120) { Broken += S.BreakWelds(60000.0); }
        TotalMs += S.LastTickMs + (FPlatformTime::Seconds() - Start) * 1000.0;
    }
    int Fallen = 0;
    for (int I = 0; I < Bricks; ++I)
    {
        const FVector Delta = (S.Pos(I) - D[I].Pos).GetAbs();
        Fallen += Delta.GetMax() > 0.5;
    }
    Line(FString::Printf(TEXT("chaos destruction bricks=%d welds=%d broken_before_hit=%d broken=%d displaced=%d mean_ms=%.3f"),
                         Bricks, S.Welds.Num(), AtRest, Broken, Fallen, TotalMs / 900.0));
}

uint64 SceneHash(uint64 I)
{
    const uint64 X = (I + 0x9E3779B97F4A7C15ull) * 0xBF58476D1CE4E5B9ull;
    return X ^ (X >> 31);
}

void Arena(int Ticks)
{
    constexpr int Dynamic = 5000;
    TArray<FDesc> D;
    for (int I = 0; I < Dynamic; ++I)
    {
        const int Ix = I % 25, Iz = I / 25 % 25, Iy = I / 625;
        const uint64 H = SceneHash(I);
        auto Jitter = [H](int Shift) { return double((H >> Shift) % 100) * 0.002; };
        FDesc B;
        B.Shape = I % 3;
        B.Motion = 2;
        B.Half = B.Shape == 0 ? FVector(0.5, 0.4, 0.6) : B.Shape == 1 ? FVector(0.5, 0, 0) : FVector(0.35, 0.4, 0);
        B.Pos = FVector(Ix * 2.0 - 24.0 + Jitter(0), Iy * 1.6 + 2.5, Iz * 2.0 - 24.0 + Jitter(8));
        D.Add(B);
    }
    D.Add(Fixed(FVector(40, 1, 40), FVector(0, -1, 0)));
    D.Add(Fixed(FVector(1, 10, 40), FVector(-31, 10, 0)));
    D.Add(Fixed(FVector(1, 10, 40), FVector(31, 10, 0)));
    D.Add(Fixed(FVector(40, 10, 1), FVector(0, 10, -31)));
    D.Add(Fixed(FVector(40, 10, 1), FVector(0, 10, 31)));
    FDesc Sweeper = Fixed(FVector(24, 0.8, 0.5), FVector(0, 0.9, 0));
    Sweeper.Motion = 1;
    const int SweeperId = D.Num();
    D.Add(Sweeper);

    FScene S(D, FOptions());
    TArray<double> Ms;
    for (int Tick = 0; Tick < Ticks; ++Tick)
    {
        if (Tick != 0 && Tick % 600 == 0)
        {
            const int Group = (Tick / 600) % 7;
            for (int I = Group; I < Dynamic; I += 7) { S.SetVelocity(I, FVector((I % 5 - 2) * 2.0, 12.0, (I % 3 - 1) * 2.0)); }
        }
        S.Bodies[SweeperId]->SetWorldRotation(FQuat(FVector::UpVector, 0.5 * Dt * (Tick + 1)));
        S.Step();
        Ms.Add(S.LastTickMs);
    }
    int Escaped = 0;
    for (int I = 0; I < Dynamic; ++I)
    {
        const FVector P = S.Pos(I);
        Escaped += P.ContainsNaN() || FMath::Abs(P.X) > 30.5 || FMath::Abs(P.Z) > 30.5 || P.Y < -0.5;
    }
    double Sum = 0.0;
    for (double V : Ms) { Sum += V; }
    Ms.Sort();
    Line(FString::Printf(TEXT("chaos arena ticks=%d mean_ms=%.3f p99_ms=%.3f escaped=%d final=%016llx"), Ticks, Sum / Ms.Num(),
                         Ms[int((Ms.Num() - 1) * 0.99)], Escaped, S.Hash()));
}
}  // namespace

int32 UChaosBenchCommandlet::Main(const FString& Params)
{
    FString Mode = TEXT("accuracy");
    FParse::Value(*Params, TEXT("mode="), Mode);
    OutPath = FPaths::ProjectSavedDir() / TEXT("chaos.txt");
    FParse::Value(*Params, TEXT("out="), OutPath);
    int32 Ticks = 1800;
    FParse::Value(*Params, TEXT("ticks="), Ticks);

    // Solver iterations; left at the project's defaults unless given.
    FChaosSolverConfiguration& Solver = UPhysicsSettings::Get()->SolverOptions;
    FParse::Value(*Params, TEXT("posit="), Solver.PositionIterations);
    FParse::Value(*Params, TEXT("velit="), Solver.VelocityIterations);
    FParse::Value(*Params, TEXT("projit="), Solver.ProjectionIterations);
    const bool bCcd = FParse::Param(*Params, TEXT("ccd"));
    // Chaos raises the inertia of small jointed bodies by default; -noconditioning turns that off.
    IConsoleVariable* Conditioning = IConsoleManager::Get().FindConsoleVariable(TEXT("p.Chaos.Solver.InertiaConditioning.Enabled"));
    if (Conditioning && FParse::Param(*Params, TEXT("noconditioning"))) { Conditioning->Set(0); }
    Line(FString::Printf(TEXT("== conditioning=%d"), Conditioning ? Conditioning->GetInt() : -1));
    Line(FString::Printf(TEXT("== mode=%s iterations position/velocity/projection=%d/%d/%d ccd=%d workers=%d"), *Mode,
                         Solver.PositionIterations, Solver.VelocityIterations, Solver.ProjectionIterations, bCcd ? 1 : 0,
                         FTaskGraphInterface::Get().GetNumWorkerThreads()));

    if (Mode == TEXT("accuracy")) { Accuracy(bCcd); }
    else if (Mode == TEXT("destruction")) { Destruction(); }
    else if (Mode == TEXT("arena")) { Arena(Ticks); }
    return 0;
}
