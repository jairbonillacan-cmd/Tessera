// Devand Engine - Crystal-Clear Animated Reflective & Translucent HDR Woodland Water
// Features 3-octave capillary ripples, true Schlick Fresnel (F0=0.02), emerald-teal absorption,
// crisp HDR GGX sun sparkles, underwater caustics shimmer & warm Amber Lantern reflections.
import common;

[[vk::binding(0, 0)]] ConstantBuffer<FrameUniforms> uFrame;
[[vk::binding(2, 0)]] Sampler2D uShadowNear;
[[vk::binding(3, 0)]] Sampler2D uShadowFar;

struct ChunkPush {
    float4 chunkOrigin;
};
[[vk::push_constant]] ChunkPush pc;

struct VSInput {
    [[vk::location(0)]] float3 pos        : POSITION;
    [[vk::location(1)]] float2 uv         : TEXCOORD0;
    [[vk::location(2)]] uint   packedMeta : TEXCOORD1;
};

struct VSOutput {
    float4 clipPos  : SV_Position;
    float3 worldPos : TEXCOORD0;
    float  skyVis   : TEXCOORD1;
};

[shader("vertex")]
VSOutput vsMain(VSInput input) {
    VSOutput outv;
    float3 worldPos = input.pos + pc.chunkOrigin.xyz;
    float t = uFrame.cameraPos.w;
    worldPos.y += sin(t * 2.0 + worldPos.x * 1.6 + worldPos.z * 1.2) * 0.018
                + cos(t * 1.5 - worldPos.x * 1.1 + worldPos.z * 1.9) * 0.012;
    outv.clipPos = mul(uFrame.viewProj, float4(worldPos, 1.0));
    outv.worldPos = worldPos;
    outv.skyVis = float((input.packedMeta >> 24u) & 15u) / 15.0;
    return outv;
}

float waterHeight(float2 xz, float t) {
    float2 p1 = xz * 1.85 + float2(t * 0.42, t * 0.28);
    float2 p2 = xz * 3.60 + float2(-t * 0.36, t * 0.44);
    float2 p3 = xz * 7.20 + float2(t * 0.55, -t * 0.48);
    return valueNoise2D(p1) * 0.52 + valueNoise2D(p2) * 0.32 + valueNoise2D(p3) * 0.16;
}

float3 evalWaterNormal(float2 xz, float t) {
    const float eps = 0.055;
    float h0 = waterHeight(xz, t);
    float hx = waterHeight(xz + float2(eps, 0.0), t);
    float hz = waterHeight(xz + float2(0.0, eps), t);
    float dx = (hx - h0) * 2.4;
    float dz = (hz - h0) * 2.4;
    return normalize(float3(-dx, 1.0, -dz));
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    float t = uFrame.cameraPos.w;
    float3 N = evalWaterNormal(inp.worldPos.xz, t);
    float3 toCam = uFrame.cameraPos.xyz - inp.worldPos;
    float camDist = length(toCam);
    float3 V = toCam / max(camDist, 0.0001);
    float3 L = normalize(uFrame.sunDir.xyz);

    float daylight = smoothstep(-0.10, 0.14, L.y);
    float3 sunTrans = evalSunTransmittance(L.y);
    float3 sunRad = sunTrans * float3(2.2, 1.9, 1.55) * uFrame.sunDir.w * daylight;

    float geomShadow = sampleCascadePoisson(
        uShadowNear,
        uFrame.lightViewProjNear,
        inp.worldPos + float3(0.0, 0.04, 0.0),
        inp.clipPos.xy,
        2.0,
        0.0008
    );
    float cloudShadow = sampleRealCloudShadow(
        inp.worldPos,
        L,
        t,
        uFrame.cloudParams.x,
        uFrame.cloudParams.y,
        uFrame.cloudParams.z
    );
    float shadow = geomShadow * cloudShadow;

    // Physically accurate water Schlick Fresnel (F0 = 0.02 -> crystal-clear down view, rich reflection at grazing!)
    float ndotv = max(dot(N, V), 0.001);
    float fresnel = 0.02 + 0.98 * pow(1.0 - ndotv, 5.0);

    // Forest pond reflects the upper azure/twilight canopy sky rather than harsh horizon glare
    float3 reflDir = reflect(-V, N);
    reflDir.y = max(reflDir.y, 0.28);
    reflDir = normalize(reflDir);
    float3 skyRefl = evalPhysicalSkyHDR(reflDir, L) * (0.35 + 0.65 * inp.skyVis) * 0.48;
    // Slight cool teal-sapphire reflection tint characteristic of pure woodland spring water
    skyRefl *= float3(0.76, 0.94, 1.12);

    // Animated sunlit caustic web + crystal-clear emerald-turquoise woodland spring water body
    float caust = pow(waterHeight(inp.worldPos.xz * 1.65, t * 1.25), 2.2) * shadow * daylight;
    float3 dayWater = float3(0.012, 0.145, 0.195);
    float3 nightWater = float3(0.006, 0.032, 0.068);
    float3 waterTint = lerp(nightWater, dayWater, daylight) * (0.38 + 0.62 * shadow);
    waterTint += float3(0.035, 0.18, 0.20) * caust * 0.65;

    float3 color = lerp(waterTint, skyRefl, clamp(fresnel * 0.92, 0.08, 0.80));

    // Crisp sparkling HDR GGX sun glints dancing across ripples
    float3 H = normalize(V + L);
    float ndoth = max(dot(N, H), 0.0);
    float sparkle = (pow(ndoth, 460.0) * 14.0 + pow(ndoth, 80.0) * 0.35) * shadow * daylight;
    color += sunRad * sparkle;

    // Shimmering warm Amber Lantern reflections & underwater glow across ripples!
    uint lightCount = min(uint(uFrame.params.x), MAX_POINT_LIGHTS);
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
        float atten = pow(saturate(1.0 - normDist * normDist), 1.9) / (1.0 + 0.34 * distSq);
        float3 lh = normalize(V + normalize(float3(lDir.x, abs(lDir.y) + 0.18, lDir.z)));
        float lSpec = pow(max(dot(N, lh), 0.0), 140.0) * 6.0;
        float3 lCol = uFrame.lights[i].colorIntensity.rgb * uFrame.lights[i].colorIntensity.w * atten;
        color += lCol * (0.10 + lSpec);
    }

    // Gentle distance fog match + inside-cloud immersion
    float fogT = smoothstep(uFrame.skyZenith.w * 1.35, uFrame.skyHorizon.w, camDist);
    color = lerp(color, evalPhysicalSkyHDR(-V, L), fogT * 0.85);
    color = applyInsideCloudFog(color, uFrame.cameraPos.xyz, -V, camDist, L, t);

    // Crystal-clear looking down (reveals mossy floor & glowing submerged lanterns), silky mirror at grazing!
    float alpha = clamp(0.24 + fresnel * 0.56 + clamp(sparkle * 0.10, 0.0, 0.22), 0.24, 0.86);
    return float4(color, alpha);
}
