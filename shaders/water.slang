// Devand Engine - Crystal-Clear Animated Reflective & Translucent HDR Woodland Water
// Features:
// - 3-octave directional capillary & swell normal ripples (distance-filtered for silky reflections)
// - True Schlick Fresnel (F0=0.02) sky reflections + multi-lobe HDR GGX sun sparkles
// - Subtle organic shoreline/bank foam & lapping wave lace
// - Crystal turquoise-emerald depth tinting & animated caustic web
// - Authentic underside Snell's Window + Total Internal Reflection when swimming underwater!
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
    // Gentle multi-wave surface undulation (freezes completely when paused!)
    worldPos.y += sin(t * 2.1 + worldPos.x * 1.55 + worldPos.z * 1.15) * 0.017
                + cos(t * 1.6 - worldPos.x * 1.05 + worldPos.z * 1.85) * 0.012
                + sin(t * 2.8 + worldPos.x * 2.40 - worldPos.z * 2.10) * 0.005;
    outv.clipPos = mul(uFrame.viewProj, float4(worldPos, 1.0));
    outv.worldPos = worldPos;
    outv.skyVis = float((input.packedMeta >> 24u) & 15u) / 15.0;
    return outv;
}

float waterHeightTiered(float2 xz, float t, float detailFade, float shaderTier) {
    // Octave 1: broad woodland breeze swell (always evaluated)
    float2 p1 = xz * 1.45 + float2(t * 0.40, t * 0.24);
    float o1 = valueNoise2D(p1);
    if (shaderTier < 0.5) {
        return o1;
    }
    // Octave 2: cross-wind medium ripples (Standard & Cinematic)
    float2 r2 = float2(xz.x * 0.80 - xz.y * 0.60, xz.x * 0.60 + xz.y * 0.80);
    float2 p2 = r2 * 3.10 + float2(-t * 0.44, t * 0.36);
    float o2 = valueNoise2D(p2);
    if (shaderTier < 1.5) {
        return o1 * 0.62 + o2 * 0.38;
    }
    // Octave 3: fine shimmering capillary micro-ripples (Cinematic only)
    float2 r3 = float2(xz.x * 0.50 + xz.y * 0.866, -xz.x * 0.866 + xz.y * 0.50);
    float2 p3 = r3 * 6.80 + float2(t * 0.62, -t * 0.54);
    float o3 = valueNoise2D(p3);

    return o1 * 0.52 + o2 * 0.32 + o3 * (0.16 * detailFade);
}

float3 evalWaterNormal(float2 xz, float t, float camDist, float shaderTier) {
    float detailFade = 1.0 - smoothstep(14.0, 52.0, camDist);
    const float eps = 0.048;
    float h0 = waterHeightTiered(xz, t, detailFade, shaderTier);
    float hx = waterHeightTiered(xz + float2(eps, 0.0), t, detailFade, shaderTier);
    float hz = waterHeightTiered(xz + float2(0.0, eps), t, detailFade, shaderTier);
    float amp = lerp(1.55, 2.75, detailFade);
    float dx = (hx - h0) * amp;
    float dz = (hz - h0) * amp;
    return normalize(float3(-dx, 1.0, -dz));
}

float sampleWaterShadow(float3 worldPos, float2 screenPos, float shadowTier) {
    if (shadowTier < 0.5) {
        return 1.0;
    }
    float3 biasedNear = worldPos + float3(0.0, 0.03, 0.0);
    float4 nearClip = mul(uFrame.lightViewProjNear, float4(biasedNear, 1.0));
    float3 nearNdc = nearClip.xyz / nearClip.w;
    float2 nearUv = nearNdc.xy * 0.5 + 0.5;
    float edge = max(abs(nearUv.x - 0.5), abs(nearUv.y - 0.5));
    if (edge < 0.44 && nearNdc.z >= 0.0 && nearNdc.z <= 1.0) {
        return sampleCascadeTiered(uShadowNear, uFrame.lightViewProjNear, biasedNear, screenPos, 1.85, 0.00055, shadowTier);
    }
    if (shadowTier < 1.5) {
        return 1.0;
    }
    return sampleCascadeTiered(uShadowFar, uFrame.lightViewProjFar, worldPos + float3(0.0, 0.08, 0.0), screenPos, 2.30, 0.00115, shadowTier);
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    float t = uFrame.cameraPos.w;
    float3 toCam = uFrame.cameraPos.xyz - inp.worldPos;
    float camDist = length(toCam);
    float3 V = toCam / max(camDist, 0.0001);
    float3 L = normalize(uFrame.sunDir.xyz);
    float underwater = uFrame.postParams.w;

    float shaderTier = uFrame.qualityParams.x;
    float shadowTier = uFrame.qualityParams.y;
    float cloudTier  = uFrame.qualityParams.z;
    float rawSky     = clamp(inp.skyVis, 0.0, 1.0);
    float sunSkyGate = smoothstep(0.03, 0.22, rawSky);

    float3 N = evalWaterNormal(inp.worldPos.xz, t, camDist, shaderTier);
    float daylight = smoothstep(-0.10, 0.14, L.y);
    float3 sunTrans = evalSunTransmittance(L.y);
    float3 sunRad = sunTrans * float3(2.35, 1.98, 1.58) * uFrame.sunDir.w * daylight;

    float geomShadow = (sunSkyGate > 0.001) ? sampleWaterShadow(inp.worldPos, inp.clipPos.xy, shadowTier) : 0.0;
    float cloudShadow = (sunSkyGate > 0.001 && cloudTier >= 0.5)
        ? sampleRealCloudShadowTiered(
            inp.worldPos,
            L,
            t,
            uFrame.cloudParams.x,
            uFrame.cloudParams.y,
            uFrame.cloudParams.z,
            cloudTier
        )
        : 1.0;
    float shadow = geomShadow * cloudShadow * sunSkyGate;

    // -------------------------------------------------------------------------
    // UNDERSIDE VIEW (Swimming underwater looking UP at the water surface!)
    // Renders authentic Snell's Window + shimmering Total Internal Reflection!
    // -------------------------------------------------------------------------
    if (underwater > 0.5 && toCam.y < 0.08) {
        float3 Ndown = -N;
        float cosTheta = max(dot(Ndown, V), 0.001);
        float tir = smoothstep(0.76, 0.46, cosTheta);
        float3 refrSky = evalPhysicalSkyHDR(normalize(float3(-V.x * 1.15, max(-V.y, 0.25), -V.z * 1.15)), L) * sunSkyGate;
        float3 snellGlow = refrSky * float3(0.55, 0.94, 1.05) + sunRad * pow(max(dot(-V, L), 0.0), 42.0) * 1.8 * sunSkyGate;
        float underCaust = (shaderTier >= 0.5 && sunSkyGate > 0.01) ? evalUnderwaterCaustics(inp.worldPos, L, t) : 0.25;
        float3 tirCol = lerp(float3(0.015, 0.145, 0.215), float3(0.055, 0.335, 0.405), saturate(underCaust * 0.75 + 0.25)) * (0.20 + 0.80 * daylight) * sunSkyGate;
        float3 underSurface = lerp(snellGlow, tirCol, tir);
        underSurface = applyUnderwaterFog(underSurface, -V, camDist, L, t, underwater);
        float underAlpha = lerp(0.26, 0.82, tir);
        return float4(underSurface, underAlpha);
    }

    // -------------------------------------------------------------------------
    // ABOVE-WATER VIEW: Fresnel Sky Reflections + Turquoise Depth + Foam + Glints
    // -------------------------------------------------------------------------
    float ndotv = max(dot(N, V), 0.001);
    float fresnel = 0.02 + 0.98 * pow(1.0 - ndotv, 5.0);

    float3 reflDir = reflect(-V, N);
    reflDir.y = max(reflDir.y, 0.22);
    reflDir = normalize(reflDir);
    float3 skyRefl = evalPhysicalSkyHDR(reflDir, L) * (rawSky * rawSky) * 0.56;
    skyRefl *= float3(0.78, 0.96, 1.14);

    // Rich animated caustic shimmer + crystal turquoise-emerald depth tinting!
    float caust = (shaderTier >= 0.5 && sunSkyGate > 0.01)
        ? evalUnderwaterCaustics(inp.worldPos - float3(0.0, 1.2, 0.0), L, t) * shadow * daylight
        : 0.0;
    float shallowBias = saturate(ndotv * 1.15);
    float3 shallowDay = float3(0.022, 0.225, 0.235);
    float3 deepDay = float3(0.008, 0.105, 0.185);
    float3 dayWater = lerp(deepDay, shallowDay, shallowBias);
    float3 nightWater = float3(0.005, 0.028, 0.064);
    float3 caveWater = float3(0.002, 0.006, 0.010);
    float3 waterTint = lerp(caveWater, lerp(nightWater, dayWater, daylight) * (0.38 + 0.62 * shadow), sunSkyGate);
    waterTint += float3(0.055, 0.280, 0.295) * caust * 0.72;

    float3 color = lerp(waterTint, skyRefl, clamp(fresnel * 0.94, 0.08, 0.84));

    // Subtle organic shoreline / bank edge foam & delicate wave crest lace (Standard/Cinematic)
    float shorelineFoam = 0.0;
    if (shaderTier >= 0.5 && sunSkyGate > 0.01) {
        float bankProximity = smoothstep(0.98, 0.72, rawSky);
        float foamNoise = fbm2D(inp.worldPos.xz * 2.4 + float2(t * 0.32, -t * 0.24));
        float rippleCrest = smoothstep(0.66, 0.86, waterHeightTiered(inp.worldPos.xz, t, 1.0, shaderTier));
        shorelineFoam = saturate(bankProximity * smoothstep(0.32, 0.72, foamNoise) * 0.58 + rippleCrest * smoothstep(0.55, 0.82, foamNoise) * 0.20);
        float3 foamCol = lerp(float3(0.18, 0.26, 0.34), float3(0.92, 0.97, 0.99), daylight) * (0.48 + 0.52 * shadow) * sunSkyGate;
        color = lerp(color, foamCol, shorelineFoam * 0.68);
    }

    // Crisp multi-lobe sparkling HDR GGX sun glints dancing across ripples (gated by shadow * sunSkyGate)
    float3 H = normalize(V + L);
    float ndoth = max(dot(N, H), 0.0);
    float sparkle = (pow(ndoth, 520.0) * 18.0 + pow(ndoth, 110.0) * 0.55) * shadow * daylight;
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
        float atten = pow(saturate(1.0 - normDist * normDist), 1.85) / (1.0 + 0.30 * distSq);
        float3 lh = normalize(V + normalize(float3(lDir.x, abs(lDir.y) + 0.18, lDir.z)));
        float lSpec = pow(max(dot(N, lh), 0.0), 150.0) * 6.8;
        float3 lCol = uFrame.lights[i].colorIntensity.rgb * uFrame.lights[i].colorIntensity.w * atten;
        color += lCol * (0.14 + lSpec);
    }

    // Distance fog + inside-cloud immersion + underwater fog
    float fogT = smoothstep(uFrame.skyZenith.w * 1.35, uFrame.skyHorizon.w, camDist);
    float3 fogCol = lerp(float3(0.0016, 0.0020, 0.0032), evalPhysicalSkyHDR(-V, L), sunSkyGate);
    color = lerp(color, fogCol, fogT * 0.85 * (1.0 - underwater));
    color = applyInsideCloudFogTiered(color, uFrame.cameraPos.xyz, -V, camDist, L, t, cloudTier);
    color = applyUnderwaterFog(color, -V, camDist, L, t, underwater);

    float alpha = clamp(0.24 + fresnel * 0.58 + shorelineFoam * 0.24 + clamp(sparkle * 0.10, 0.0, 0.22), 0.24, 0.90);
    return float4(color, alpha);
}
