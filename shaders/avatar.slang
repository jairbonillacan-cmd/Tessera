// Devand Engine - Lit Articulated Voxel Explorer Character Shader (Linear HDR!)
import common;

[[vk::binding(0, 0)]] ConstantBuffer<FrameUniforms> uFrame;
[[vk::binding(2, 0)]] Sampler2D uShadowNear;
[[vk::binding(3, 0)]] Sampler2D uShadowFar;

struct VSInput {
    [[vk::location(0)]] float3 pos    : POSITION;
    [[vk::location(1)]] float3 normal : NORMAL;
    [[vk::location(2)]] float4 color  : COLOR0; // rgb = linear albedo, a = emissive factor (0..1)
};

struct VSOutput {
    float4 clipPos  : SV_Position;
    float3 worldPos : TEXCOORD0;
    float3 normal   : TEXCOORD1;
    float4 color    : COLOR0;
};

[shader("vertex")]
VSOutput vsMain(VSInput inp) {
    VSOutput outv;
    outv.clipPos = mul(uFrame.viewProj, float4(inp.pos, 1.0));
    outv.worldPos = inp.pos;
    outv.normal = inp.normal;
    outv.color = inp.color;
    return outv;
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    float3 N = normalize(inp.normal);
    float3 V = normalize(uFrame.cameraPos.xyz - inp.worldPos);
    float3 L = normalize(uFrame.sunDir.xyz);
    float sunIntensity = uFrame.sunDir.w;

    float3 albedo = inp.color.rgb;
    float emissive = inp.color.a;

    float daylight = smoothstep(-0.10, 0.14, L.y);
    float3 sunTrans = evalSunTransmittance(L.y);
    float3 sunRad = sunTrans * float3(2.05, 1.80, 1.45) * sunIntensity * daylight;

    float geomShadow = sampleCascadePoisson(
        uShadowNear,
        uFrame.lightViewProjNear,
        inp.worldPos + N * 0.04,
        inp.clipPos.xy,
        2.0,
        0.0008
    );
    float cloudShadow = sampleRealCloudShadow(
        inp.worldPos,
        L,
        uFrame.cameraPos.w,
        uFrame.cloudParams.x,
        uFrame.cloudParams.y,
        uFrame.cloudParams.z
    );
    float shadow = geomShadow * cloudShadow;

    float hemi = N.y * 0.5 + 0.5;
    float3 skyAmb = evalPhysicalSkyHDR(float3(0.0, 0.65, 0.0), L) * (0.28 + 0.16 * daylight);
    float3 groundAmb = float3(0.14, 0.11, 0.08) * (0.40 + 0.60 * daylight);
    float3 ambient = lerp(groundAmb, skyAmb, hemi);

    float3 direct = evalDirectPBR(N, V, L, albedo, 0.68, 0.04, sunRad * shadow);
    float rim = pow(1.0 - saturate(dot(N, V)), 3.2) * (0.14 + 0.22 * shadow) * daylight;
    float3 color = albedo * ambient + direct + sunRad * rim * 0.24;

    uint lightCount = min(uint(uFrame.params.x), MAX_POINT_LIGHTS);
    float t = uFrame.cameraPos.w;
    for (uint i = 0u; i < lightCount; i++) {
        float3 lPos = uFrame.lights[i].posRadius.xyz;
        float radius = uFrame.lights[i].posRadius.w;
        float3 toLight = lPos - inp.worldPos;
        float distSq = dot(toLight, toLight);
        if (distSq > radius * radius) {
            continue;
        }
        float dist = sqrt(max(distSq, 0.0001));
        float3 lDir = toLight / dist;
        float normDist = dist / radius;
        float atten = pow(saturate(1.0 - normDist * normDist), 1.85) / (1.0 + 0.24 * distSq);
        float flicker = 0.965 + 0.035 * sin(t * 5.6 + lPos.x * 1.9 + lPos.z * 2.7);
        float wrap = saturate((dot(N, lDir) + 0.50) / 1.50);
        float3 lCol = uFrame.lights[i].colorIntensity.rgb * uFrame.lights[i].colorIntensity.w * flicker;
        color += albedo * lCol * atten * wrap;
    }

    // Held Amber Lantern & backpack charm bloom gloriously in HDR!
    if (emissive > 0.01) {
        color += albedo * emissive * 5.2;
    }

    float3 toCamA = uFrame.cameraPos.xyz - inp.worldPos;
    float distA = length(toCamA);
    color = applyInsideCloudFog(color, uFrame.cameraPos.xyz, -toCamA / max(distA, 0.0001), distA, L, t);

    return float4(color, 1.0);
}
