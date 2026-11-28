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
    // Wrap particle volume cleanly in a 34m box following the camera
    float box = 34.0;
    float3 drift = float3(
        sin(t * (0.45 + seed.x * 0.5) + id) * 1.8 + t * 0.35,
        cos(t * (0.55 + seed.y * 0.4) + id * 1.7) * 0.9 - t * 0.14,
        cos(t * (0.40 + seed.z * 0.5) + id * 0.9) * 1.8
    );
    float3 rawPos = seed * box + drift;
    float3 rel = frac((rawPos - uFrame.cameraPos.xyz) / box + 0.5) - 0.5;
    float3 worldPos = uFrame.cameraPos.xyz + rel * box;
    // Keep particles above flat woodland ground (y = 16.4 .. 28.0)
    worldPos.y = 16.5 + frac(seed.y + t * 0.015 * (0.5 - seed.x)) * 12.0;

    // Extract camera right & up vectors from inverse view-projection / camera basis
    float3 toCam = normalize(uFrame.cameraPos.xyz - worldPos);
    float3 right = normalize(cross(float3(0.0, 1.0, 0.0), toCam));
    float3 up = cross(toCam, right);

    float night = smoothstep(0.16, -0.06, uFrame.sunDir.y);
    float isFirefly = step(0.45, seed.x);
    float size = lerp(0.036, 0.055, isFirefly * night);

    float3 billboardPos = worldPos + (right * c.x + up * c.y) * size;
    outv.clipPos = mul(uFrame.viewProj, float4(billboardPos, 1.0));
    outv.uv = c;

    // Day: soft sunlit golden dust motes; Twilight/Night: pulsing HDR fireflies!
    float pulse = 0.45 + 0.55 * sin(t * (2.6 + seed.z * 3.2) + id * 4.1);
    float sunVis = sampleShadowFast(uShadowNear, uFrame.lightViewProjNear, worldPos);
    float distFade = 1.0 - smoothstep(10.0, 16.5, length(worldPos - uFrame.cameraPos.xyz));

    float3 dayCol = float3(2.8, 2.2, 1.25) * sunVis * smoothstep(-0.05, 0.15, uFrame.sunDir.y);
    float3 nightCol = lerp(float3(3.6, 2.4, 0.55), float3(1.2, 3.4, 1.4), step(0.72, seed.z)) * (0.4 + 0.6 * isFirefly) * night;
    float3 col = lerp(dayCol, nightCol, night) * pulse;
    float alpha = distFade * pulse * lerp(0.55 * sunVis, 0.95, night);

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
