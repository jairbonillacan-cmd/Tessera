// Devand Engine - Hydrodynamic Free-Surface Sloped & Flow-Advected HDR Woodland Water
// Features:
// - Reads mesher.rs free-surface packing: uv = flow_vel.xz, bits 3..11 = C0 smooth vertex slope XZ
//   (on +Y faces; constant WATER tile layer = 19), bits 13..21 = flowSpeed (0..4 m/s),
//   bits 28..32 = depthNorm (1..=15 -> 0..1; 0 fallback -> 1.0)
// - Depth- & speed-scaled 4-wave Gerstner displacement restricted strictly to top faces (+Y)
// - C0-continuous interpolated smooth slope normals (zero diagonal triangle seams!) + flow-advected
//   32x32 WATER tile & dual-frequency capillary ripples (world-space UVs on side curtains; pause-frozen!)
// - Lacy translucent white-turquoise foam in rapids & waterfalls (`flowSpeed`), zero fake foam on ponds
// - Depth-graduated opacity: shallow thin puddles (`alpha 0.34..0.52`) -> deep ponds (`0.48..0.92`)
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
    [[vk::location(1)]] float2 uv         : TEXCOORD0; // packed [flow_vel.x, flow_vel.z] (m/s)
    [[vk::location(2)]] uint   packedMeta : TEXCOORD1;
};

struct VSOutput {
    float4 clipPos       : SV_Position;
    float3 worldPos      : TEXCOORD0;
    float2 baseXZ        : TEXCOORD1;
    float2 flowVelXZ     : TEXCOORD2;
    float  skyVis        : TEXCOORD3;
    float  waveCrest     : TEXCOORD4;
    float  flowSpeed     : TEXCOORD5;
    float  depthNorm     : TEXCOORD6;
    float2 smoothSlopeXZ : TEXCOORD7;
    nointerpolation uint normalIdx : TEXCOORD8;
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
    uint normalIdx  = input.packedMeta & 7u;
    uint sxQ        = min((input.packedMeta >> 3u) & 15u, 14u);
    uint szQ        = min((input.packedMeta >> 7u) & 15u, 14u);
    float2 smoothSlopeXZ = (normalIdx == 2u)
        ? float2((float(sxQ) / 7.0) - 1.0, (float(szQ) / 7.0) - 1.0)
        : float2(0.0, 0.0);
    float flowSpeed = float((input.packedMeta >> 13u) & 255u) / 255.0 * 4.0;
    float skyVis    = float((input.packedMeta >> 24u) & 15u) / 15.0;
    uint rawDepth   = (input.packedMeta >> 28u) & 15u;
    float depthNorm = (rawDepth == 0u) ? 1.0 : (float(rawDepth - 1u) / 14.0);
    float3 faceN    = unpackVoxelNormal(normalIdx);

    outv.baseXZ = worldPos.xz;
    float crest = 0.5;
    // Proportional Gerstner displacement strictly on horizontal top faces (+Y):
    // damped on thin puddles (never clips below slabs!) and fast slopes (zero edge seams!)
    if (faceN.y > 0.5) {
        float waveScale = lerp(0.12, 1.0, smoothstep(0.06, 0.48, depthNorm))
                        * lerp(1.0, 0.35, saturate(flowSpeed * 0.45));
        float3 disp, nUnused;
        evalGerstner4(worldPos.xz, t, disp, nUnused, crest);
        worldPos.x += disp.x * 0.45 * waveScale;
        worldPos.y += disp.y * waveScale;
        worldPos.z += disp.z * 0.45 * waveScale;
    }

    outv.clipPos       = mul(uFrame.viewProj, float4(worldPos, 1.0));
    outv.worldPos      = worldPos;
    outv.flowVelXZ     = input.uv;
    outv.skyVis        = skyVis;
    outv.waveCrest     = crest;
    outv.flowSpeed     = flowSpeed;
    outv.depthNorm     = depthNorm;
    outv.smoothSlopeXZ = smoothSlopeXZ;
    outv.normalIdx     = normalIdx;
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
    float2 advectedXZ,
    float3 slopeN,
    float2 tileNormalXY,
    float t,
    float camDist,
    float shaderTier,
    float flowSpeed,
    out float crest
) {
    float3 dispUnused, gerstnerN;
    evalGerstner4(advectedXZ, t, dispUnused, gerstnerN, crest);

    float distAtten = 1.0 - smoothstep(18.0, 74.0, camDist);
    float rapidBoost = 1.0 + saturate(flowSpeed * 0.40) * 0.35;

    // Local tangent basis aligned to the reconstructed sloped free-surface normal `slopeN`
    float3 slopeT = normalize(cross(slopeN, float3(0.0, 0.0, 1.0)));
    float3 slopeB = cross(slopeT, slopeN);

    float2 perturb = float2(
        gerstnerN.x * lerp(1.32, 2.38, distAtten) + tileNormalXY.x * lerp(0.18, 0.42, distAtten),
        gerstnerN.z * lerp(1.32, 2.38, distAtten) + tileNormalXY.y * lerp(0.18, 0.42, distAtten)
    ) * rapidBoost;

    if (shaderTier >= 0.5 && camDist < 42.0) {
        float detailFade = 1.0 - smoothstep(12.0, 42.0, camDist);
        const float eps = 0.044;
        float h0 = waterCapillaryHeight(advectedXZ, t, detailFade, shaderTier);
        float hx = waterCapillaryHeight(advectedXZ + float2(eps, 0.0), t, detailFade, shaderTier);
        float hz = waterCapillaryHeight(advectedXZ + float2(0.0, eps), t, detailFade, shaderTier);
        float microAmp = lerp(0.84, 2.15, detailFade) * rapidBoost;
        perturb.x -= (hx - h0) * microAmp;
        perturb.y -= (hz - h0) * microAmp;
    }

    return normalize(slopeN + slopeT * perturb.x + slopeB * perturb.y);
}

float sampleWaterShadow(float3 worldPos, float2 screenPos, float shadowTier) {
    if (shadowTier < 0.5) {
        return 1.0;
    }
    float invShadowRes = (uFrame.postParams.y > 0.00001) ? uFrame.postParams.y : (1.0 / 2048.0);
    float3 biasedNear = worldPos + float3(0.0, 0.03, 0.0);
    float4 nearClip = mul(uFrame.lightViewProjNear, float4(biasedNear, 1.0));
    float3 nearNdc = nearClip.xyz / nearClip.w;
    float2 nearUv = nearNdc.xy * 0.5 + 0.5;
    float edge = max(abs(nearUv.x - 0.5), abs(nearUv.y - 0.5));
    if (edge < 0.44 && nearNdc.z >= 0.0 && nearNdc.z <= 1.0) {
        return sampleCascadeTiered(uShadowNear, uFrame.lightViewProjNear, biasedNear, screenPos, 1.85, 0.00055, shadowTier, invShadowRes);
    }
    if (shadowTier < 1.5) {
        return 1.0;
    }
    return sampleCascadeTiered(uShadowFar, uFrame.lightViewProjFar, worldPos + float3(0.0, 0.08, 0.0), screenPos, 2.30, 0.00115, shadowTier, invShadowRes);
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
    float flowSpeed  = inp.flowSpeed;
    float depthNorm  = saturate(inp.depthNorm);
    float2 flowVel   = inp.flowVelXZ;

    float3 T, B, geomN;
    unpackVoxelTBN(inp.normalIdx, T, B, geomN);
    bool isTopFace  = (geomN.y > 0.5);
    bool isSideFace = (abs(geomN.y) <= 0.5);

    // World-space UV for vertical side curtains (`input.uv` carries `flowVelXZ`, NOT face UVs!)
    float2 sideUV = float2(dot(inp.worldPos, T), -inp.worldPos.y);
    float2 advectedXZ = inp.baseXZ - flowVel * (t * 0.45);
    float stillWeight = 1.0 - saturate(flowSpeed * 0.55);

    // Sample counter-drifting / flow-advected 32x32 WATER tile (`tiles::WATER = 19`) albedo & normals
    // (bits 3..11 on +Y faces carry smooth vertex slope XZ, so WATER tile layer is constant 19.0;
    // 100% driven by `t = uFrame.cameraPos.w` -> freezes completely when paused!)
    const float tileLayer = 19.0;
    float sideScroll = 0.58 + flowSpeed * 0.72;
    float2 flowUV1 = isSideFace
        ? (sideUV * 0.85 + float2(0.0, -t * sideScroll))
        : (inp.baseXZ * 0.52 - flowVel * (t * 0.45) + float2(t * 0.085, t * 0.048) * stillWeight);
    float2 flowUV2 = isSideFace
        ? (sideUV * 1.45 + float2(0.23, -t * (sideScroll * 1.45)))
        : (float2(inp.baseXZ.x * 0.72 - inp.baseXZ.y * 0.42, inp.baseXZ.x * 0.42 + inp.baseXZ.y * 0.72) * 0.62
           - flowVel * (t * 0.62) + float2(-t * 0.062, t * 0.074) * stillWeight);

    float3 tileAlb1 = uAlbedoArray.Sample(float3(flowUV1, tileLayer)).rgb;
    float3 tileAlb2 = uAlbedoArray.Sample(float3(flowUV2, tileLayer)).rgb;
    float3 waterTileAlb = lerp(tileAlb1, tileAlb2, 0.46);

    float3 tileN1 = uNormalArray.Sample(float3(flowUV1, tileLayer)).xyz * 2.0 - 1.0;
    float3 tileN2 = uNormalArray.Sample(float3(flowUV2, tileLayer)).xyz * 2.0 - 1.0;
    float2 tileNormalXY = (tileN1.xy + tileN2.xy) * 0.78;

    float waveCrest = inp.waveCrest;
    float3 N;
    if (isTopFace) {
        // C0-continuous interpolated smooth slope normal across triangles & cells (zero diagonal seams!)
        float3 slopeN = normalize(float3(-inp.smoothSlopeXZ.x, 1.0, -inp.smoothSlopeXZ.y));
        N = evalTopWaterNormal(inp.baseXZ, advectedXZ, slopeN, tileNormalXY, t, camDist, shaderTier, flowSpeed, waveCrest);
    } else {
        // Volumetric water side / underside faces: perturb face TBN with downward-rushing normals!
        float sideWave = sin(t * (3.2 + flowSpeed * 1.4) + inp.worldPos.y * 5.6 + (inp.worldPos.x + inp.worldPos.z) * 2.4) * 0.16;
        float2 sidePerturb = tileNormalXY * 0.60 + float2(sideWave * 0.45, sideWave);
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
    // ABOVE-WATER, SHALLOW PUDDLE & VOLUMETRIC WATERFALL VIEW:
    // - Shadow-Map & Overhanging Canopy Modulated Reflections
    // - Depth-Graduated Turquoise-Cerulean Beer-Lambert Volume + Wave-Crest SSS
    // - Dynamic White Foam in Rapids & Waterfalls (zero fake foam on quiet ponds!)
    // - Depth-Graduated Alpha (`0.34..0.52` shallow puddles -> `0.48..0.92` ponds/falls)
    // -------------------------------------------------------------------------
    float3 Nview = (dot(N, V) < 0.0) ? -N : N;
    float ndotv = max(dot(Nview, V), 0.001);
    float fresnel = 0.11 + 0.89 * pow(1.0 - ndotv, 3.8);

    float3 reflDir = reflect(-V, Nview);
    reflDir.y = max(reflDir.y, 0.16);
    reflDir = normalize(reflDir);

    float canopyOpen = rawSky * rawSky;
    float shadowReflVis = lerp(0.28, 1.0, geomShadow * lerp(0.58, 1.0, cloudShadow));
    float3 openSkyRefl = evalPhysicalSkyHDR(reflDir, L) * float3(0.78, 0.97, 1.15) * (0.86 * lerp(1.35, 1.0, daylight));
    float3 shadowSilhouette = lerp(float3(0.008, 0.024, 0.044), float3(0.028, 0.092, 0.128), daylight) * sunSkyGate;
    float3 skyRefl = lerp(shadowSilhouette, openSkyRefl, shadowReflVis) * canopyOpen;

    // Depth-graduated Beer-Lambert emerald-cerulean water volume tinted by WATER tile!
    float depthT = smoothstep(0.04, 0.48, depthNorm);
    float bankProximity = smoothstep(0.98, 0.62, rawSky);
    float caust = (shaderTier >= 0.5 && sunSkyGate > 0.01)
        ? evalUnderwaterCaustics(inp.worldPos - float3(0.0, 1.15, 0.0), L, t) * shadow * daylight
        : 0.0;
    float opticalPath = lerp(1.60, 0.36, ndotv) * lerp(1.0, 0.54, bankProximity) * lerp(0.45, 1.0, depthT);
    float3 beerTransmit = exp(-opticalPath * float3(0.84, 0.24, 0.17));
    float3 shallowBedDay = float3(0.068, 0.455, 0.515); // crisp luminous shallow emerald-turquoise
    float3 deepColDay    = float3(0.018, 0.205, 0.395); // rich cerulean-emerald pond depth
    float tileLum = dot(waterTileAlb, float3(0.299, 0.587, 0.114));
    float3 tileChroma = waterTileAlb / max(tileLum, 0.18);
    float rippleRelief = clamp(0.84 + (tileLum - 0.34) * 0.68, 0.74, 1.24);
    float3 dayWater = lerp(deepColDay, shallowBedDay, saturate(beerTransmit.g * 0.84 + bankProximity * 0.28 + (1.0 - depthT) * 0.24));
    dayWater *= lerp(float3(1.0, 1.0, 1.0), clamp(tileChroma, 0.72, 1.32), 0.32) * rippleRelief;

    float3 nightWater = float3(0.008, 0.048, 0.118);
    float3 caveWater = float3(0.0020, 0.0060, 0.0110);
    float3 waterTint = lerp(caveWater, lerp(nightWater, dayWater, daylight) * (0.44 + 0.56 * shadow), sunSkyGate);
    waterTint += float3(0.075, 0.360, 0.390) * caust * (0.76 + 0.30 * bankProximity) * lerp(0.55, 1.0, depthT);

    // Turquoise-cerulean subsurface scatter on sunlit wave crests & aerated rapids
    float sssForward = pow(saturate(dot(-V, L)), 3.0);
    float crestFactor = saturate(waveCrest * 0.76 + (1.0 - ndotv) * 0.30);
    float3 crestSSS = float3(0.052, 0.435, 0.460) * sunColor * (0.28 + 0.72 * sssForward) * crestFactor * shadow * daylight;
    waterTint += crestSSS * (0.68 * lerp(0.55, 1.0, depthT));

    float3 color = lerp(waterTint, skyRefl, clamp(fresnel * 0.90, 0.12, 0.84));

    // Dynamic lacy white foam over translucent turquoise water:
    // - Quiet ponds (`flowSpeed == 0`): ONLY subtle natural bank meniscus (zero artificial foam!)
    // - Rapids & dam-break waves (`flowSpeed > 0.35`): high-contrast lacy white foam ribbons!
    // - Vertical waterfalls (`isSideFace`): crisp falling white streaks showing turquoise between strands!
    float totalFoam = 0.0;
    if (shaderTier >= 0.5 && sunSkyGate > 0.01) {
        float foamFlow = smoothstep(0.35, 2.05, flowSpeed);
        if (isSideFace) {
            float cascadeStreakA = fbm2D(float2(sideUV.x * 3.8, sideUV.y * 1.15 - t * (1.85 + flowSpeed * 0.90)));
            float cascadeStreakB = valueNoise2D(float2(sideUV.x * 7.6 + 4.1, sideUV.y * 2.35 - t * (2.75 + flowSpeed * 1.20)));
            float cascadeTex = cascadeStreakA * 0.60 + cascadeStreakB * 0.40;
            float sideActive = smoothstep(0.20, 1.40, flowSpeed);
            float ribbons = pow(smoothstep(0.44, 0.84, cascadeTex), 1.35) * (0.16 + 0.72 * sideActive);
            float fineSpray = pow(smoothstep(0.66, 0.92, cascadeStreakB), 1.4) * sideActive * 0.38;
            totalFoam = saturate(ribbons + fineSpray);
        } else {
            float foamNoise = fbm2D(advectedXZ * 2.65 + float2(t * 0.24, -t * 0.18) * stillWeight);
            float lapWave = 0.5 + 0.5 * sin(t * 2.25 + foamNoise * 5.4 + (advectedXZ.x + advectedXZ.y) * 1.5);
            float bankKiss = bankProximity * smoothstep(0.24, 0.64, foamNoise * 0.68 + lapWave * 0.38) * lerp(0.45, 1.0, depthT);
            float meniscusEdge = smoothstep(0.50, 0.88, bankProximity) * smoothstep(0.26, 0.68, lapWave) * 0.54 * lerp(0.50, 1.0, depthT);
            float rapidA = fbm2D(advectedXZ * 3.25 - flowVel * (t * 0.38));
            float rapidB = valueNoise2D(advectedXZ * 6.80 - flowVel * (t * 0.55) + float2(7.3, 13.1));
            float rapidTex = rapidA * 0.62 + rapidB * 0.38;
            float rapidStreaks = foamFlow * pow(smoothstep(0.40, 0.82, rapidTex * 0.78 + waveCrest * 0.30), 1.35) * 0.82;
            float rapidSpray = foamFlow * smoothstep(0.68, 0.90, rapidB) * 0.34;
            totalFoam = saturate(bankKiss * 0.68 + meniscusEdge + rapidStreaks + rapidSpray);
        }
        float3 foamCol = lerp(float3(0.24, 0.42, 0.50), float3(0.95, 0.99, 1.00), daylight) * (0.56 + 0.44 * shadow) * sunSkyGate;
        color = lerp(color, foamCol, totalFoam * 0.68);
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
        color += lCol * (0.045 + lSpec * 1.15);
    }

    // Distance fog + inside-cloud immersion + underwater fog
    float fogT = smoothstep(uFrame.skyZenith.w * 1.35, uFrame.skyHorizon.w, camDist);
    float fogAmt = fogT * 0.85 * (1.0 - underwater);
    if (fogAmt > 0.002) {
        float3 fogCol = lerp(float3(0.0016, 0.0020, 0.0032), evalPhysicalSkyHDR(-V, L), sunSkyGate);
        color = lerp(color, fogCol, fogAmt);
    }
    color = applyInsideCloudFogTiered(color, uFrame.cameraPos.xyz, -V, camDist, L, t, cloudTier);
    color = applyUnderwaterFog(color, -V, camDist, L, t, underwater);

    // Depth-graduated translucent alpha:
    // - Shallow thin puddles (`depthNorm < 0.25`): `0.34..=0.52` revealing wet stone clearly below
    // - Deep ponds & pouring waterfalls: `0.48..=0.92` (`~0.52..0.68` straight down -> `0.92` grazing/foamy)
    float minAlpha = isSideFace ? 0.48 : lerp(0.34, 0.48, depthT);
    float maxAlpha = isSideFace ? 0.92 : lerp(0.54, 0.92, smoothstep(0.05, 0.35, depthNorm));
    float baseAlpha = isSideFace ? lerp(0.52, 0.64, saturate(flowSpeed * 0.40)) : lerp(0.34, 0.48, depthT);
    float alpha = clamp(
        baseAlpha + fresnel * lerp(0.24, 0.42, isSideFace ? 1.0 : depthT) + totalFoam * 0.22 + clamp(sparkle * 0.08, 0.0, 0.16),
        minAlpha,
        maxAlpha
    );
    return float4(color, alpha);
}
