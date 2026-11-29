// Devand Engine - GPU Procedural Atmospheric Particles (Sunlit Forest Motes & Twilight Fireflies)
// Zero CPU vertex uploads per frame: SV_VertexID expands 320 world-wrapped billboard quads!
import common;

[[vk::binding(0, 0)]] ConstantBuffer<FrameUniforms> uFrame;
[[vk::binding(2, 0)]] Sampler2D uShadowNear;

struct VSOutput {
    float4 clipPos : SV_Position;
    float2 uv      : TEXCOORD0;
    float4 color   : COLOR0;
};

[shader("vertex")]
VSOutput vsMain(uint vertexId : SV_VertexID) {
    VSOutput outv;
    // Strict outdoor skylight gate: NEVER render floating dust or fireflies inside caves/chapels!
    float playerSky = uFrame.qualityParams.w;
    if (playerSky <= 0.35) {
        outv.clipPos = float4(2.0, 2.0, 2.0, 1.0);
        outv.uv = float2(0.0, 0.0);
        outv.color = float4(0.0, 0.0, 0.0, 0.0);
        return outv;
    }

    uint quadIdx = vertexId / 6u;
    uint cornerIdx = vertexId % 6u;

    static const float2 CORNERS[6] = {
        float2(-1.0, -1.0), float2( 1.0, -1.0), float2( 1.0,  1.0),
        float2(-1.0, -1.0), float2( 1.0,  1.0), float2(-1.0,  1.0)
    };
    float2 c = CORNERS[cornerIdx];

    float id = float(quadIdx);
    float3 seed = float3(
        hash21(float2(id * 1.13, 7.1)),
        hash21(float2(id * 2.31, 13.7)),
        hash21(float2(id * 3.77, 29.3))
    );

    float t = uFrame.cameraPos.w;
    // Wrap particle volume cleanly in a 34m box following the camera & valley terrain height
    float box = 34.0;
    float3 drift = float3(
        sin(t * (0.45 + seed.x * 0.5) + id) * 1.8 + t * 0.35,
        cos(t * (0.55 + seed.y * 0.4) + id * 1.7) * 0.9 - t * 0.14,
        cos(t * (0.40 + seed.z * 0.5) + id * 0.9) * 1.8
    );
    float3 rawPos = seed * box + drift;
    float3 rel = frac((rawPos - uFrame.cameraPos.xyz) / box + 0.5) - 0.5;
    float3 worldPos = uFrame.cameraPos.xyz + rel * box;
    // Smoothly anchor particle band around camera / valley hills (never floating under clearing!)
    worldPos.y = max(uFrame.cameraPos.y - 6.0, 16.3) + frac(seed.y + t * 0.015 * (0.5 - seed.x)) * 13.0;

    float3 toCam = normalize(uFrame.cameraPos.xyz - worldPos);
    float3 right = normalize(cross(float3(0.0, 1.0, 0.0), toCam));
    float3 up = cross(toCam, right);

    // Delicate tiny sunlit pollen/dust specks by day (0.022..0.030m); glowing warm gold/emerald
    // fireflies at dusk & night (0.042..0.058m, L.y < 0.12)!
    float night = smoothstep(0.12, -0.06, uFrame.sunDir.y);
    float isFirefly = step(0.42, seed.x);
    float daySize = lerp(0.022, 0.030, seed.z);
    float nightSize = lerp(0.042, 0.058, seed.z);
    float size = lerp(daySize, nightSize, isFirefly * night);

    float3 billboardPos = worldPos + (right * c.x + up * c.y) * size;
    outv.clipPos = mul(uFrame.viewProj, float4(billboardPos, 1.0));
    outv.uv = c;

    float pulse = 0.42 + 0.58 * sin(t * (2.6 + seed.z * 3.2) + id * 4.1);
    float sunVis = sampleShadowFast(uShadowNear, uFrame.lightViewProjNear, worldPos);
    float distFade = 1.0 - smoothstep(9.5, 16.5, length(worldPos - uFrame.cameraPos.xyz));
    float skyFade = smoothstep(0.35, 0.65, playerSky);

    float3 dayCol = float3(1.90, 1.62, 1.05) * sunVis * smoothstep(-0.04, 0.14, uFrame.sunDir.y);
    float3 nightCol = lerp(float3(3.4, 2.25, 0.50), float3(1.15, 3.15, 1.30), step(0.70, seed.z)) * (0.42 + 0.58 * isFirefly) * night;
    float3 col = lerp(dayCol, nightCol, night) * pulse;
    float alpha = distFade * skyFade * pulse * lerp(0.38 * sunVis, 0.92, night);

    outv.color = float4(col, alpha);
    return outv;
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    float r2 = dot(inp.uv, inp.uv);
    if (r2 > 1.0) {
        discard;
    }
    float glow = exp(-r2 * 4.2);
    return float4(inp.color.rgb * glow, inp.color.a * glow);
}
