// Devand Engine - Crystal-Legible 4-Wave Gerstner Reflective & Translucent HDR Woodland Water
// Features:
// - 4-wave directional Gerstner displacement restricted strictly to top faces (+Y) so side & bottom
//   volumetric water faces stay flush with banks/air/sub-voxels (100% pause-frozen!)
// - Dual-frequency procedural capillary waves blended with hand-crafted 32x32 WATER tile albedo &
//   normal maps (~1.45x normal contrast) for crystal readability even looking straight down!
// - Shadow-map & overhanging canopy modulated reflections (Ruin Bridge, pavilion arches & shore trees!)
// - Recalibrated turquoise-cerulean Beer-Lambert depth tinting & crest SSS + natural Fresnel (0.11..1.0)
// - Exterior surface alpha 0.48..=0.92 (~0.52..0.68 looking down, keeping caustics & submerged piers clear!)
// - Authentic underside Snell's Window + Total Internal Reflection when swimming underwater!
import common;

[[vk::binding(0, 0)]] ConstantBuffer<FrameUniforms> uFrame;
[[vk::binding(1, 0)]] Sampler2DArray uAlbedoArray;
[[vk::binding(2, 0)]] Sampler2D uShadowNear;
[[vk::binding(3, 0)]] Sampler2D uShadowFar;
[[vk::binding(4, 0)]] Sampler2DArray uNormalArray;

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
    float4 clipPos   : SV_Position;
    float3 worldPos  : TEXCOORD0;
    float2 baseXZ    : TEXCOORD1;
    float2 uv        : TEXCOORD2;
    float  skyVis    : TEXCOORD3;
    float  waveCrest : TEXCOORD4;
    nointerpolation uint normalIdx : TEXCOORD5;
    nointerpolation uint tileIdx   : TEXCOORD6;
};

// Shared 4-wave directional Gerstner surface evaluator (drives BOTH top-face vertex displacement AND
// analytical fragment normals; reads strictly `t = uFrame.cameraPos.w` -> 100% pause-frozen!)
void evalGerstnerWave(
    float2 xz,
    float t,
    float2 dir,
    float k,
    float amp,
    float steep,
    float speed,
    inout float3 disp,
    inout float3 tangent,
    inout float3 binormal
) {
    float phase = dot(dir, xz) * k + t * speed;
    float c = cos(phase);
    float s = sin(phase);
    float qa = steep * amp;
    float wa = k * amp;
    float qwa = steep * wa;

    disp.x += qa * dir.x * c;
    disp.y += amp * s;
    disp.z += qa * dir.y * c;

    tangent.x -= qwa * dir.x * dir.x * s;
    tangent.y += wa * dir.x * c;
    tangent.z -= qwa * dir.x * dir.y * s;

    binormal.x -= qwa * dir.x * dir.y * s;
    binormal.y += wa * dir.y * c;
    binormal.z -= qwa * dir.y * dir.y * s;
}

void evalGerstner4(float2 xz, float t, out float3 disp, out float3 normal, out float crest) {
    disp = float3(0.0, 0.0, 0.0);
    float3 T = float3(1.0, 0.0, 0.0);
    float3 B = float3(0.0, 0.0, 1.0);

    evalGerstnerWave(xz, t, float2( 0.8602,  0.5099), 1.35, 0.015, 0.26, 1.65, disp, T, B);
    evalGerstnerWave(xz, t, float2(-0.5824,  0.8129), 1.95, 0.011, 0.24, 1.95, disp, T, B);
    evalGerstnerWave(xz, t, float2( 0.3193, -0.9477), 2.85, 0.007, 0.22, 2.35, disp, T, B);
    evalGerstnerWave(xz, t, float2(-0.9204, -0.3910), 4.10, 0.004, 0.18, 2.75, disp, T, B);

    normal = normalize(cross(B, T));
    crest = saturate(disp.y / 0.037 * 0.5 + 0.5);
}

[shader("vertex")]
VSOutput vsMain(VSInput input) {
    VSOutput outv;
    float3 worldPos = input.pos + pc.chunkOrigin.xyz;
    float t = uFrame.cameraPos.w;
    uint normalIdx = input.packedMeta & 7u;
    uint tileIdx   = (input.packedMeta >> 3u) & 255u;
    float3 faceN   = unpackVoxelNormal(normalIdx);

    outv.baseXZ = worldPos.xz;
    float crest = 0.5;
    // Apply Gerstner wave displacement strictly on horizontal top faces (+Y) so meshed side &
    // underside faces stay cleanly aligned with adjacent blocks, air, and sculpted sub-voxels!
    if (faceN.y > 0.5) {
        float3 disp, nUnused;
        evalGerstner4(worldPos.xz, t, disp, nUnused, crest);
        worldPos.x += disp.x * 0.45;
        worldPos.y += disp.y;
        worldPos.z += disp.z * 0.45;
    }

    outv.clipPos   = mul(uFrame.viewProj, float4(worldPos, 1.0));
    outv.worldPos  = worldPos;
    outv.uv        = input.uv;
    outv.skyVis    = float((input.packedMeta >> 24u) & 15u) / 15.0;
    outv.waveCrest = crest;
    outv.normalIdx = normalIdx;
    outv.tileIdx   = tileIdx;
    return outv;
}

float waterCapillaryHeight(float2 xz, float t, float detailFade, float shaderTier) {
    // Dual-frequency cross-breeze capillary ripples (crisp readability even looking straight down!)
    float2 r1 = float2(xz.x * 0.80 - xz.y * 0.60, xz.x * 0.60 + xz.y * 0.80);
    float o1 = valueNoise2D(r1 * 2.85 + float2(-t * 0.46, t * 0.36));
    float2 r2 = float2(xz.x * 0.50 + xz.y * 0.866, -xz.x * 0.866 + xz.y * 0.50);
    float o2 = valueNoise2D(r2 * 5.95 + float2(t * 0.64, -t * 0.52));
    if (shaderTier < 1.5) {
        return o1 * 0.68 + o2 * (0.32 * detailFade);
    }
    float2 r3 = float2(xz.x * 0.94 + xz.y * 0.34, -xz.x * 0.34 + xz.y * 0.94);
    float o3 = valueNoise2D(r3 * 9.80 + float2(-t * 0.78, -t * 0.62));
    return o1 * 0.54 + o2 * (0.30 * (0.35 + 0.65 * detailFade)) + o3 * (0.16 * detailFade);
}

float3 evalTopWaterNormal(
    float2 baseXZ,
    float2 tileNormalXY,
    float t,
    float camDist,
    float shaderTier,
    out float crest
) {
    float3 dispUnused, gerstnerN;
    evalGerstner4(baseXZ, t, dispUnused, gerstnerN, crest);

    float distAtten = 1.0 - smoothstep(18.0, 74.0, camDist);
    // ~1.45x crisp wave slope contrast so surface ripples & sky sheen read clearly from top-down!
    float3 waveN = normalize(float3(
        gerstnerN.x * lerp(1.32, 2.38, distAtten) + tileNormalXY.x * lerp(0.18, 0.42, distAtten),
        gerstnerN.y,
        gerstnerN.z * lerp(1.32, 2.38, distAtten) + tileNormalXY.y * lerp(0.18, 0.42, distAtten)
    ));
    if (shaderTier < 0.5) {
        return waveN;
    }

    float detailFade = 1.0 - smoothstep(12.0, 54.0, camDist);
    const float eps = 0.044;
    float h0 = waterCapillaryHeight(baseXZ, t, detailFade, shaderTier);
    float hx = waterCapillaryHeight(baseXZ + float2(eps, 0.0), t, detailFade, shaderTier);
    float hz = waterCapillaryHeight(baseXZ + float2(0.0, eps), t, detailFade, shaderTier);
    float microAmp = lerp(0.84, 2.15, detailFade);
    return normalize(float3(
        waveN.x - (hx - h0) * microAmp,
        waveN.y,
        waveN.z - (hz - h0) * microAmp
    ));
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

    float3 T, B, geomN;
    unpackVoxelTBN(inp.normalIdx, T, B, geomN);
    bool isTopFace = (geomN.y > 0.5);
    bool isSideFace = (abs(geomN.y) <= 0.5);

    // Sample the hand-crafted 32x32 WATER tile albedo & normal maps with counter-drifting layers
    // (100% driven by `t = uFrame.cameraPos.w` -> freezes completely when paused!)
    float tileLayer = float(inp.tileIdx);
    float2 flowUV1 = isSideFace
        ? (inp.uv + float2(0.0, -t * 0.34))
        : (inp.baseXZ * 0.52 + float2(t * 0.085, t * 0.048));
    float2 flowUV2 = isSideFace
        ? (inp.uv * 1.45 + float2(0.23, -t * 0.52))
        : (float2(inp.baseXZ.x * 0.72 - inp.baseXZ.y * 0.42, inp.baseXZ.x * 0.42 + inp.baseXZ.y * 0.72) * 0.62
           + float2(-t * 0.062, t * 0.074));

    float3 tileAlb1 = uAlbedoArray.Sample(float3(flowUV1, tileLayer)).rgb;
    float3 tileAlb2 = uAlbedoArray.Sample(float3(flowUV2, tileLayer)).rgb;
    float3 waterTileAlb = lerp(tileAlb1, tileAlb2, 0.46);

    float3 tileN1 = uNormalArray.Sample(float3(flowUV1, tileLayer)).xyz * 2.0 - 1.0;
    float3 tileN2 = uNormalArray.Sample(float3(flowUV2, tileLayer)).xyz * 2.0 - 1.0;
    float2 tileNormalXY = (tileN1.xy + tileN2.xy) * 0.78;

    float waveCrest = inp.waveCrest;
    float3 N;
    if (isTopFace) {
        N = evalTopWaterNormal(inp.baseXZ, tileNormalXY, t, camDist, shaderTier, waveCrest);
    } else {
        // Volumetric water side / underside faces: perturb face TBN with flowing tile normals!
        float sideWave = sin(t * 3.1 + inp.worldPos.y * 5.2 + (inp.worldPos.x + inp.worldPos.z) * 2.4) * 0.14;
        float2 sidePerturb = tileNormalXY * 0.55 + float2(sideWave * 0.45, sideWave);
        N = normalize(geomN + T * sidePerturb.x + B * sidePerturb.y);
        waveCrest = saturate(0.55 + sideWave * 1.6);
    }

    float daylight = smoothstep(-0.10, 0.14, L.y);
    float3 sunColor = evalNaturalSunColor(L.y);
    float3 sunRad = sunColor * (0.94 * uFrame.sunDir.w) * daylight;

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
    if (underwater > 0.5 && isTopFace && toCam.y < 0.08) {
        float3 Ndown = -N;
        float cosTheta = max(dot(Ndown, V), 0.001);
        float tir = smoothstep(0.76, 0.46, cosTheta);
        float3 refrSky = evalPhysicalSkyHDR(normalize(float3(-V.x * 1.15, max(-V.y, 0.25), -V.z * 1.15)), L) * sunSkyGate;
        float3 snellGlow = refrSky * float3(0.55, 0.94, 1.05) + sunRad * pow(max(dot(-V, L), 0.0), 42.0) * 1.8 * sunSkyGate;
        float underCaust = (shaderTier >= 0.5 && sunSkyGate > 0.01) ? evalUnderwaterCaustics(inp.worldPos, L, t) : 0.25;
        float3 tirCol = lerp(float3(0.018, 0.165, 0.235), float3(0.068, 0.365, 0.435), saturate(underCaust * 0.75 + 0.25)) * (0.20 + 0.80 * daylight) * sunSkyGate;
        float3 underSurface = lerp(snellGlow, tirCol, tir);
        underSurface = applyUnderwaterFog(underSurface, -V, camDist, L, t, underwater);
        float underAlpha = lerp(0.26, 0.82, tir);
        return float4(underSurface, underAlpha);
    }

    // -------------------------------------------------------------------------
    // ABOVE-WATER & VOLUMETRIC SIDE-WALL VIEW:
    // - Shadow-Map & Overhanging Canopy Modulated Reflections (Bridge, Arches & Trees!)
    // - Recalibrated Turquoise-Cerulean Beer-Lambert Depth + Wave-Crest SSS + WATER Tile Detail
    // - Elevated Natural Fresnel (0.11..1.0), Crisp Meniscus Foam & Anti-Aliased Sun Sparkles
    // -------------------------------------------------------------------------
    float3 Nview = (dot(N, V) < 0.0) ? -N : N;
    float ndotv = max(dot(Nview, V), 0.001);
    float fresnel = 0.11 + 0.89 * pow(1.0 - ndotv, 3.8);

    float3 reflDir = reflect(-V, Nview);
    reflDir.y = max(reflDir.y, 0.16);
    reflDir = normalize(reflDir);

    // Modulate sky reflections by BOTH overhanging skylight occlusion AND real-time shadow maps
    // so the Ruin Bridge, pavilion arches, and overhanging shore trees cast cool darkened silhouettes!
    float canopyOpen = rawSky * rawSky;
    float shadowReflVis = lerp(0.28, 1.0, geomShadow * lerp(0.58, 1.0, cloudShadow));
    float3 openSkyRefl = evalPhysicalSkyHDR(reflDir, L) * float3(0.76, 0.96, 1.15) * 0.68;
    float3 shadowSilhouette = lerp(float3(0.008, 0.024, 0.044), float3(0.032, 0.095, 0.125), daylight) * sunSkyGate;
    float3 skyRefl = lerp(shadowSilhouette, openSkyRefl, shadowReflVis) * canopyOpen;

    // Recalibrated turquoise-cerulean Beer-Lambert water volume tinted subtly by pixel-art WATER tile!
    float bankProximity = smoothstep(0.98, 0.62, rawSky);
    float caust = (shaderTier >= 0.5 && sunSkyGate > 0.01)
        ? evalUnderwaterCaustics(inp.worldPos - float3(0.0, 1.15, 0.0), L, t) * shadow * daylight
        : 0.0;
    float opticalPath = lerp(1.60, 0.36, ndotv) * lerp(1.0, 0.54, bankProximity);
    float3 beerTransmit = exp(-opticalPath * float3(0.84, 0.24, 0.17));
    float3 shallowBedDay = float3(0.088, 0.445, 0.490); // crisp luminous shallow woodland turquoise
    float3 deepColDay    = float3(0.026, 0.220, 0.375); // rich cerulean-teal water column depth
    float tileLum = dot(waterTileAlb, float3(0.299, 0.587, 0.114));
    float3 tileChroma = waterTileAlb / max(tileLum, 0.18);
    float rippleRelief = clamp(0.84 + (tileLum - 0.34) * 0.68, 0.74, 1.24);
    float3 dayWater = lerp(deepColDay, shallowBedDay, saturate(beerTransmit.g * 0.84 + bankProximity * 0.28));
    dayWater *= lerp(float3(1.0, 1.0, 1.0), clamp(tileChroma, 0.72, 1.32), 0.32) * rippleRelief;

    float3 nightWater = float3(0.008, 0.038, 0.082);
    float3 caveWater = float3(0.0020, 0.0060, 0.0110);
    float3 waterTint = lerp(caveWater, lerp(nightWater, dayWater, daylight) * (0.44 + 0.56 * shadow), sunSkyGate);
    waterTint += float3(0.075, 0.360, 0.390) * caust * (0.76 + 0.30 * bankProximity);

    // Turquoise-cerulean subsurface scatter on sunlit wave crests (strictly gated by daylight & sky!)
    float sssForward = pow(saturate(dot(-V, L)), 3.0);
    float crestFactor = saturate(waveCrest * 0.76 + (1.0 - ndotv) * 0.30);
    float3 crestSSS = float3(0.052, 0.435, 0.460) * sunColor * (0.28 + 0.72 * sssForward) * crestFactor * shadow * daylight;
    waterTint += crestSSS * 0.68;

    float3 color = lerp(waterTint, skyRefl, clamp(fresnel * 0.90, 0.12, 0.84));

    // Crisp animated shoreline meniscus foam along stone banks, piers, pouring side sheets & crests!
    float shorelineFoam = 0.0;
    if (shaderTier >= 0.5 && sunSkyGate > 0.01) {
        float2 foamCoord = isSideFace ? (inp.worldPos.xz + float2(0.0, inp.worldPos.y * 1.4)) : inp.baseXZ;
        float foamNoise = fbm2D(foamCoord * 2.75 + float2(t * 0.32, -t * 0.24));
        float lapWave = 0.5 + 0.5 * sin(t * 2.25 + foamNoise * 5.4 + (foamCoord.x + foamCoord.y) * 1.5);
        float bankKiss = bankProximity * smoothstep(0.20, 0.60, foamNoise * 0.68 + lapWave * 0.38);
        float meniscusEdge = smoothstep(0.46, 0.88, bankProximity) * smoothstep(0.24, 0.66, lapWave) * 0.62;
        float sideCascade = isSideFace ? (smoothstep(0.45, 0.82, foamNoise) * 0.30) : 0.0;
        float crestLace = smoothstep(0.74, 0.94, waveCrest) * smoothstep(0.54, 0.82, foamNoise) * 0.20;
        shorelineFoam = saturate(bankKiss * 0.74 + meniscusEdge + sideCascade + crestLace);
        float3 foamCol = lerp(float3(0.20, 0.30, 0.38), float3(0.96, 0.99, 1.00), daylight) * (0.52 + 0.48 * shadow) * sunSkyGate;
        color = lerp(color, foamCol, shorelineFoam * 0.78);
    }

    // Crisp anti-aliased sparkling HDR GGX sun glints (distance-filtered, zero blown-out neon!)
    float3 H = normalize(V + L);
    float ndoth = max(dot(Nview, H), 0.0);
    float distFilter = saturate(camDist / 68.0);
    float tightPow = lerp(420.0, 96.0, distFilter);
    float tightGain = lerp(8.8, 1.9, distFilter);
    float broadPow = lerp(105.0, 44.0, distFilter);
    float sparkle = (pow(ndoth, tightPow) * tightGain + pow(ndoth, broadPow) * 0.42) * shadow * daylight;
    color += sunRad * sparkle;

    // Warm candle-amber lantern reflections & gentle underwater glow across ripples!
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
        float atten = pow(saturate(1.0 - normDist * normDist), 2.0) / (1.0 + 0.40 * distSq);
        float3 lh = normalize(V + normalize(float3(lDir.x, abs(lDir.y) + 0.18, lDir.z)));
        float lSpec = pow(max(dot(Nview, lh), 0.0), 150.0) * 4.2;
        float3 candleTint = lerp(uFrame.lights[i].colorIntensity.rgb, float3(1.0, 0.72, 0.42), 0.65);
        float3 lCol = candleTint * (uFrame.lights[i].colorIntensity.w * 0.58) * atten;
        color += lCol * (0.14 + lSpec);
    }

    // Distance fog + inside-cloud immersion + underwater fog
    float fogT = smoothstep(uFrame.skyZenith.w * 1.35, uFrame.skyHorizon.w, camDist);
    float3 fogCol = lerp(float3(0.0016, 0.0020, 0.0032), evalPhysicalSkyHDR(-V, L), sunSkyGate);
    color = lerp(color, fogCol, fogT * 0.85 * (1.0 - underwater));
    color = applyInsideCloudFogTiered(color, uFrame.cameraPos.xyz, -V, camDist, L, t, cloudTier);
    color = applyUnderwaterFog(color, -V, camDist, L, t, underwater);

    // Clearly legible translucent exterior water alpha (0.48..=0.92; ~0.52..0.68 looking down!)
    float baseAlpha = isSideFace ? 0.56 : 0.48;
    float alpha = clamp(baseAlpha + fresnel * 0.42 + shorelineFoam * 0.24 + clamp(sparkle * 0.08, 0.0, 0.16), 0.48, 0.92);
    return float4(color, alpha);
}
