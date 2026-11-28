// Devand Engine - 2-Cascade Directional Sun Shadow Map Pass (Opaque + 0.125m/0.25m Micro-Voxels + Alpha-Cutout Flora)
import common;

[[vk::binding(0, 0)]] ConstantBuffer<FrameUniforms> uFrame;
[[vk::binding(1, 0)]] Sampler2DArray uTexArray;

struct ShadowPush {
    float4 chunkOrigin; // xyz = chunk world origin, w = cascade index (0 = Near, 1 = Far)
};
[[vk::push_constant]] ShadowPush pc;

struct VSInput {
    [[vk::location(0)]] float3 pos        : POSITION;
    [[vk::location(1)]] float2 uv         : TEXCOORD0;
    [[vk::location(2)]] uint   packedMeta : TEXCOORD1;
};

struct VSOutput {
    float4 clipPos : SV_Position;
    float2 uv      : TEXCOORD0;
    nointerpolation uint tileIdx : TEXCOORD1;
    nointerpolation uint flags   : TEXCOORD2;
};

[shader("vertex")]
VSOutput vsShadow(VSInput input) {
    VSOutput output;
    float3 worldPos = input.pos + pc.chunkOrigin.xyz;
    uint flags = (input.packedMeta >> 21u) & 7u;
    bool isFoliage = (flags & 2u) != 0u;
    bool isCutout  = (flags & 4u) != 0u;

    // Exact 1:1 wind sway match with `voxel.slang` (strictly driven by `uFrame.cameraPos.w` -> freezes on pause!)
    if (isFoliage) {
        float t = uFrame.cameraPos.w;
        float amp = isCutout ? ((1.0 - input.uv.y) * 0.062) : 0.014;
        float wave = sin(t * 1.9 + worldPos.x * 0.72 + worldPos.z * 0.52) * 0.65
                   + sin(t * 3.4 + worldPos.x * 1.35 - worldPos.z * 0.92) * 0.35;
        worldPos.x += wave * amp;
        worldPos.z += wave * amp * 0.55;
    }

    float4x4 lvp = (pc.chunkOrigin.w < 0.5) ? uFrame.lightViewProjNear : uFrame.lightViewProjFar;
    output.clipPos = mul(lvp, float4(worldPos, 1.0));
    output.uv = input.uv;
    output.tileIdx = (input.packedMeta >> 3u) & 255u;
    output.flags = flags;
    return output;
}

[shader("fragment")]
void fsShadow(VSOutput inp) {
    if ((inp.flags & 4u) != 0u) {
        float alpha = uTexArray.Sample(float3(inp.uv, float(inp.tileIdx))).a;
        if (alpha < 0.42) {
            discard;
        }
    }
}

// Real-time 3rd-Person / Isometric Explorer depth-only shadow vertex entry point
// Matches `AvatarVertex` (location 0 = world-space `pos` at offset 0, stride = sizeof(AvatarVertex))
struct AvatarShadowVSInput {
    [[vk::location(0)]] float3 pos : POSITION;
};

[shader("vertex")]
float4 vsAvatarShadow(AvatarShadowVSInput input) : SV_Position {
    float4x4 lvp = (pc.chunkOrigin.w < 0.5) ? uFrame.lightViewProjNear : uFrame.lightViewProjFar;
    return mul(lvp, float4(input.pos, 1.0));
}
