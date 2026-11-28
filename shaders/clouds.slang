// Devand Engine - Real 3D Volumetric / Isometric Floating Cloud Mesh Shader (Linear HDR!)
// Synchronized 1:1 with `sampleRealCloudShadow` so moving clouds cast real moving shadows!
import common;

[[vk::binding(0, 0)]] ConstantBuffer<FrameUniforms> uFrame;

struct CloudPush {
    float4 offsetAndScale;
};
[[vk::push_constant]] CloudPush pc;

struct VSInput {
    [[vk::location(0)]] float3 pos    : POSITION;
    [[vk::location(1)]] float3 normal : NORMAL;
    [[vk::location(2)]] float  height : TEXCOORD0;
};

struct VSOutput {
    float4 clipPos  : SV_Position;
    float3 worldPos : TEXCOORD0;
    float3 normal   : TEXCOORD1;
    float  height   : TEXCOORD2;
};

[shader("vertex")]
VSOutput vsMain(VSInput inp) {
    VSOutput outv;
    float3 worldPos = inp.pos + pc.offsetAndScale.xyz;
    outv.clipPos = mul(uFrame.viewProj, float4(worldPos, 1.0));
    outv.worldPos = worldPos;
    outv.normal = inp.normal;
    outv.height = inp.height;
    return outv;
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    float3 N = normalize(inp.normal);
    float3 L = normalize(uFrame.sunDir.xyz);
    float3 V = normalize(uFrame.cameraPos.xyz - inp.worldPos);

    float daylight = smoothstep(-0.14, 0.14, L.y);
    float twilight = 1.0 - smoothstep(0.05, 0.42, L.y);
    float3 sunTrans = evalSunTransmittance(L.y);

    // Sculptural multi-scattering volumetric cloud lighting (HDR crowns + silver-lining rim!)
    float ndotl = saturate(dot(N, L) * 0.58 + 0.42);
    float topMask = saturate(inp.height * 0.72 + max(N.y, 0.0) * 0.36);
    float powder = 1.0 - exp(- (0.4 + inp.height * 1.8) * 1.4); // Beer-powder volumetric depth!
    float silverLining = pow(saturate(dot(-V, L)), 5.0) * (0.75 + 0.85 * twilight) * daylight;

    float3 litColor = lerp(float3(1.85, 1.82, 1.78), sunTrans * float3(2.8, 1.48, 0.80), twilight * 0.82)
                    * (0.08 + 0.92 * daylight);
    float3 skyTint = evalPhysicalSkyHDR(float3(0.0, 0.45, 0.0), L);
    float3 shadeColor = lerp(
        skyTint * 0.48 + float3(0.03, 0.05, 0.12),
        float3(0.32, 0.20, 0.38),
        twilight * daylight * 0.65
    );

    float3 col = lerp(shadeColor, litColor, saturate(topMask * 0.62 + ndotl * 0.46) * powder);
    col += sunTrans * float3(2.8, 1.85, 1.05) * silverLining * 0.68;

    // Seamless atmospheric horizon fade
    float dist = length(inp.worldPos.xz - uFrame.cameraPos.xz);
    float fade = 1.0 - smoothstep(135.0, 250.0, dist);
    float3 viewDir = normalize(inp.worldPos - uFrame.cameraPos.xyz);
    float3 skyCol = evalPhysicalSkyHDR(viewDir, L);
    col = lerp(skyCol, col, fade);

    return float4(col, saturate(fade * 0.94));
}
