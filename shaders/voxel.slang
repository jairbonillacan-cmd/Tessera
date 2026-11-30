// Devand Engine - Full HDR PBR Voxel, 0.125m/0.25m Micro-Voxel, Sculpted Tree & Flora Shader
// Features:
// - 3-Channel PBR Texture2DArray (Albedo + Tangent-Space Normal Map + Roughness/Metallic/AO/Emissive)
// - Cook-Torrance GGX Specular + Tighter 2-Cascade 16-Tap Weighted Poisson Soft Shadows
// - Slope-Scaled Normal-Offset Bias (zero acne & zero peter-panning on 1m & 0.125m micro-voxels!)
// - Crevice Contact Darkening on Voxel AO corners + Real 3D Cloud Shadows
// - Propagated 3D Skylight Visibility + Foliage SSS + Wind Sway (100% pause-frozen!)
// - Underwater Caustics Shimmer + Beer-Lambert Underwater Vision Fog + Inside-Cloud Mist
import common;

[[vk::binding(0, 0)]] ConstantBuffer<FrameUniforms> uFrame;
[[vk::binding(1, 0)]] Sampler2DArray uAlbedoArray;
[[vk::binding(2, 0)]] Sampler2D uShadowNear;
[[vk::binding(3, 0)]] Sampler2D uShadowFar;
[[vk::binding(4, 0)]] Sampler2DArray uNormalArray;
[[vk::binding(5, 0)]] Sampler2DArray uMaterialArray;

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
    float2 uv        : TEXCOORD1;
    float  ao        : TEXCOORD2;
    float  skyVis    : TEXCOORD3;
    nointerpolation uint normalIdx : TEXCOORD4;
    nointerpolation uint tileIdx   : TEXCOORD5;
    nointerpolation uint flags     : TEXCOORD6; // bit0=emissive, bit1=foliage/SSS, bit2=cutout flora
};

static const float AO_CURVE[4] = { 0.24, 0.52, 0.79, 1.00 };

[shader("vertex")]
VSOutput vsMain(VSInput input) {
    VSOutput outv;
    float3 worldPos = input.pos + pc.chunkOrigin.xyz;
    uint meta = input.packedMeta;

    uint normalIdx = meta & 7u;
    uint tileIdx   = (meta >> 3u) & 255u;
    uint aoLevel   = (meta >> 11u) & 3u;
    uint flags     = ((meta >> 21u) & 7u) | (((meta >> 28u) & 3u) << 3u);
    uint skyInt    = (meta >> 24u) & 15u;

    bool isFoliage = (flags & 2u) != 0u;
    bool isCutout  = (flags & 4u) != 0u;

    if (isFoliage) {
        float t = uFrame.cameraPos.w;
        float amp = isCutout ? ((1.0 - input.uv.y) * 0.062) : 0.014;
        float wave = sin(t * 1.9 + worldPos.x * 0.72 + worldPos.z * 0.52) * 0.65
                   + sin(t * 3.4 + worldPos.x * 1.35 - worldPos.z * 0.92) * 0.35;
        worldPos.x += wave * amp;
        worldPos.z += wave * amp * 0.55;
    }

    float3 renderPos = worldPos;
    if (!isCutout && uFrame.miningBoxMin.w > 0.001 && uFrame.miningBoxMax.w > 0.001) {
        float3 vNorm = unpackVoxelNormal(normalIdx);
        float3 probe = worldPos - vNorm * 0.012;
        if (all(probe >= uFrame.miningBoxMin.xyz) && all(probe <= uFrame.miningBoxMax.xyz)) {
            float tHit = uFrame.cameraPos.w;
            float pulse = uFrame.miningBoxMax.w;
            float3 tremor = float3(
                sin(tHit * 74.0 + worldPos.y * 5.0),
                cos(tHit * 89.0 + worldPos.x * 5.0),
                sin(tHit * 63.0 + worldPos.z * 5.0)
            ) * (0.0038 * pulse);
            renderPos += tremor - vNorm * (0.0055 * pulse);
        }
    }

    outv.clipPos   = mul(uFrame.viewProj, float4(renderPos, 1.0));
    outv.worldPos  = worldPos;
    outv.uv        = input.uv;
    outv.ao        = AO_CURVE[aoLevel];
    outv.skyVis    = float(skyInt) / 15.0;
    outv.normalIdx = normalIdx;
    outv.tileIdx   = tileIdx;
    outv.flags     = flags;
    return outv;
}

// Quality-tiered CSM shadow sampling:
// - shadowTier == 0 (Off): bypasses sampling completely (returns 1.0)
// - shadowTier == 1 (Low): Near cascade only with 4-tap rotated PCF
// - shadowTier == 2 (Medium): Near + Far cascades with 8-tap rotated Poisson
// - shadowTier == 3 (High) / 4 (Ultra): Near + Far 16-tap weighted rotated Poisson
float sampleBlendedCascadedShadow(
    float3 worldPos,
    float3 geomNormal,
    float3 sunDir,
    float2 screenPos,
    bool isCutout,
    float shadowTier
) {
    if (shadowTier < 0.5) {
        return 1.0;
    }
    float ndotl = dot(geomNormal, sunDir);
    if (!isCutout && ndotl <= 0.0) {
        return 0.0;
    }
    float cosTheta = saturate(ndotl);
    float sinTheta = sqrt(max(1.0 - cosTheta * cosTheta, 0.0));

    float nearSpread = (shadowTier >= 3.5) ? 1.50 : 1.85;
    float farSpread  = (shadowTier >= 3.5) ? 2.10 : 2.35;

    float normOffNear = isCutout ? 0.012 : (0.014 + 0.026 * sinTheta);
    float normOffFar  = isCutout ? 0.036 : (0.046 + 0.084 * sinTheta);
    float depthBiasNear = isCutout ? 0.00030 : (0.00032 + 0.00052 * (1.0 - cosTheta));
    float depthBiasFar  = isCutout ? 0.00075 : (0.00080 + 0.00095 * (1.0 - cosTheta));

    float3 biasedNear = worldPos + geomNormal * normOffNear;
    float3 biasedFar  = worldPos + geomNormal * normOffFar;

    float4 nearClip = mul(uFrame.lightViewProjNear, float4(biasedNear, 1.0));
    float3 nearNdc = nearClip.xyz / nearClip.w;
    float2 nearUv = nearNdc.xy * 0.5 + 0.5;
    float edge = max(abs(nearUv.x - 0.5), abs(nearUv.y - 0.5));
    bool inNearDepth = (nearNdc.z >= 0.0 && nearNdc.z <= 1.0);

    float invShadowRes = (uFrame.postParams.y > 0.00001) ? uFrame.postParams.y : (1.0 / 2048.0);

    // Low tier: Near cascade only (smoothly fades out past Near cascade boundary)
    if (shadowTier < 1.5) {
        if (inNearDepth && edge < 0.48) {
            float sNear = sampleCascadePCF4(uShadowNear, uFrame.lightViewProjNear, biasedNear, screenPos, 1.75, depthBiasNear, invShadowRes);
            float fadeT = smoothstep(0.38, 0.48, edge);
            return lerp(sNear, 1.0, fadeT);
        }
        return 1.0;
    }

    if (inNearDepth && edge < 0.36) {
        return sampleCascadeTiered(uShadowNear, uFrame.lightViewProjNear, biasedNear, screenPos, nearSpread, depthBiasNear, shadowTier, invShadowRes);
    } else if (inNearDepth && edge < 0.48) {
        float sNear = sampleCascadeTiered(uShadowNear, uFrame.lightViewProjNear, biasedNear, screenPos, nearSpread, depthBiasNear, shadowTier, invShadowRes);
        float sFar  = sampleCascadeTiered(uShadowFar,  uFrame.lightViewProjFar,  biasedFar,  screenPos, farSpread,  depthBiasFar,  shadowTier, invShadowRes);
        float blendT = smoothstep(0.36, 0.48, edge);
        return lerp(sNear, sFar, blendT);
    } else {
        return sampleCascadeTiered(uShadowFar, uFrame.lightViewProjFar, biasedFar, screenPos, farSpread, depthBiasFar, shadowTier, invShadowRes);
    }
}

// Quality-tiered Volumetric Sun Shafts (God Rays): 4 steps on Standard, 6 steps on Cinematic,
// with single midpoint cloud occlusion lookup for fast mobile/Apple Silicon execution!
float3 evalGodRaysHDR(
    float3 camPos,
    float3 worldPos,
    float3 sunDir,
    float2 screenPos,
    float strength,
    float shaderTier,
    float shadowTier,
    float cloudTier
) {
    if (shaderTier < 0.5 || shadowTier < 0.5 || strength <= 0.01 || sunDir.y <= 0.01) {
        return float3(0.0, 0.0, 0.0);
    }
    float3 ray = worldPos - camPos;
    float totalDist = length(ray);
    float marchDist = min(totalDist, 58.0);
    if (marchDist < 1.2) {
        return float3(0.0, 0.0, 0.0);
    }
    float3 rayDir = ray / totalDist;

    float cosTheta = dot(rayDir, sunDir);
    float sunDot = saturate(cosTheta);
    float g = 0.72;
    float g2 = g * g;
    float hgPhase = (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * cosTheta, 0.055), 1.5));
    float forwardShaft = pow(sunDot, 4.0) * 0.90 + pow(sunDot, 16.0) * 0.55;
    float phase = clamp(hgPhase * 0.65 + forwardShaft * 0.85, 0.02, 2.65);

    int steps = (shaderTier >= 1.5) ? 6 : 4;
    float stepLen = marchDist / float(steps);
    float jitter = interleavedGradientNoise(screenPos);
    float accum = 0.0;
    float cloudVis = sampleRealCloudShadowTiered(
        camPos + rayDir * (marchDist * 0.5),
        sunDir,
        uFrame.cameraPos.w,
        uFrame.cloudParams.x,
        uFrame.cloudParams.y,
        uFrame.cloudParams.z,
        cloudTier
    );

    for (int i = 0; i < steps; i++) {
        float d = (float(i) + jitter) * stepLen;
        float3 samplePos = camPos + rayDir * d;
        float vis = (shadowTier < 1.5 || d < uFrame.cloudParams.w * 0.92)
            ? sampleShadowFast(uShadowNear, uFrame.lightViewProjNear, samplePos)
            : sampleShadowFast(uShadowFar,  uFrame.lightViewProjFar,  samplePos);
        float heightDensity = exp(-max(samplePos.y - 16.0, 0.0) * 0.048);
        accum += vis * heightDensity;
    }

    float tierScale = (shaderTier >= 1.5) ? 1.0 : 0.72;
    float density = (accum * cloudVis / float(steps)) * (marchDist / 58.0);
    float daylight = smoothstep(-0.08, 0.14, sunDir.y);
    float3 sunColor = evalNaturalSunColor(sunDir.y);
    float3 shaftTint = sunColor * float3(1.22, 1.14, 0.96);
    return shaftTint * density * phase * strength * daylight * 0.56 * tierScale;
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    float3 arrayUv = float3(inp.uv, float(inp.tileIdx));
    float4 albedoSample = uAlbedoArray.Sample(arrayUv);
    bool isFoliage   = (inp.flags & 2u) != 0u;
    bool isCutout    = (inp.flags & 4u) != 0u;
    bool isSubmerged = (inp.flags & 8u) != 0u;
    bool isWetBank   = (inp.flags & 16u) != 0u;

    if (isCutout && albedoSample.a < 0.42) {
        discard;
    }

    float shaderTier = uFrame.qualityParams.x;
    float shadowTier = uFrame.qualityParams.y;
    float cloudTier  = uFrame.qualityParams.z;

    float4 matSample = uMaterialArray.Sample(arrayUv);
    float roughness = clamp(matSample.r, 0.06, 1.0);
    float metallic  = matSample.g;
    float microAo   = matSample.b;
    float emissive  = matSample.a;

    float3 T, B, geomN;
    unpackVoxelTBN(inp.normalIdx, T, B, geomN);
    float3 toCam = uFrame.cameraPos.xyz - inp.worldPos;
    float camDist = length(toCam);
    float3 V = toCam / max(camDist, 0.0001);

    float normalMaxDist = (shaderTier < 0.5) ? 18.0 : ((shaderTier < 1.5) ? 42.0 : 62.0);
    float3 N = geomN;
    if (!isCutout && camDist < normalMaxDist) {
        float3 nTex = uNormalArray.Sample(arrayUv).xyz * 2.0 - 1.0;
        float normalStrength = (1.0 - smoothstep(normalMaxDist * 0.45, normalMaxDist, camDist)) * 0.94;
        nTex.xy *= normalStrength;
        N = normalize(T * nTex.x + B * nTex.y + geomN * max(nTex.z, 0.2));
    }

    float3 albedo = albedoSample.rgb;
    float3 L = normalize(uFrame.sunDir.xyz);
    float sunIntensity = uFrame.sunDir.w;
    float t = uFrame.cameraPos.w;
    float underwater = uFrame.postParams.w;

    // Lightweight world-space tonal & roughness macro-variation on Standard/Cinematic tiers
    if (shaderTier >= 0.5) {
        float worldMacro = valueNoise2D(inp.worldPos.xz * 0.09);
        float macroShift = worldMacro - 0.5;
        if (inp.tileIdx == 0u) {
            albedo *= lerp(float3(0.94, 0.97, 0.94), float3(1.06, 1.03, 0.93), worldMacro);
        } else if (inp.tileIdx == 2u || inp.tileIdx == 16u) {
            albedo *= lerp(0.94, 1.06, worldMacro);
        } else if (inp.tileIdx == 3u || inp.tileIdx == 17u) {
            albedo *= lerp(0.93, 1.07, worldMacro);
        } else if (isFoliage && !isCutout) {
            albedo *= lerp(0.93, 1.08, worldMacro);
        } else if (!isCutout && emissive < 0.02) {
            albedo *= lerp(float3(0.96, 0.97, 0.98), float3(1.04, 1.03, 1.01), worldMacro);
        }
        if (!isCutout && metallic < 0.25 && emissive < 0.02) {
            roughness = clamp(roughness + macroShift * 0.10, 0.06, 1.0);
        }
    }

    // Crisp 10-stage (0..=9) 32x32 pixel-art Voronoi & radial fracture animation on actively mined block!
    if (!isCutout && uFrame.miningBoxMin.w > 0.001) {
        float3 crackProbe = inp.worldPos - geomN * 0.012;
        if (all(crackProbe >= uFrame.miningBoxMin.xyz) && all(crackProbe <= uFrame.miningBoxMax.xyz)) {
            float progress = clamp(uFrame.miningBoxMin.w, 0.0, 0.999);
            float stage = floor(progress * 10.0);
            float stageT = (stage + 1.0) / 10.0;

            float3 boxSize = max(uFrame.miningBoxMax.xyz - uFrame.miningBoxMin.xyz, float3(0.0625, 0.0625, 0.0625));
            float3 rel = saturate((inp.worldPos - uFrame.miningBoxMin.xyz) / boxSize);
            float2 faceUv;
            if (abs(geomN.y) > 0.5) {
                faceUv = rel.xz;
            } else if (abs(geomN.x) > 0.5) {
                faceUv = float2(rel.z, 1.0 - rel.y);
            } else {
                faceUv = float2(rel.x, 1.0 - rel.y);
            }

            // Snap fracture pattern onto 32x32 pixel-art grid matching block texels
            float2 qUv = (floor(faceUv * 32.0) + 0.5) / 32.0;
            float2 dc = qUv - float2(0.5, 0.5);
            float distC = length(dc);
            float ang = atan2(dc.y, dc.x);
            float faceSeed = float(inp.normalIdx) * 3.17 + dot(floor(uFrame.miningBoxMin.xyz), float3(1.13, 2.71, 4.19));

            // 3x3 Voronoi cellular fracture borders (f2 - f1 == 0 along polygon cracks)
            float2 vp = qUv * 4.5 + float2(frac(faceSeed * 0.37) * 5.0, frac(faceSeed * 0.61) * 5.0);
            float2 cellI = floor(vp);
            float2 cellF = frac(vp);
            float f1 = 8.0;
            float f2 = 8.0;
            for (int oy = -1; oy <= 1; oy++) {
                for (int ox = -1; ox <= 1; ox++) {
                    float2 nb = float2(float(ox), float(oy));
                    float2 cid = cellI + nb;
                    float2 pt = float2(
                        0.15 + 0.70 * hash21(cid + float2(11.3, 4.7)),
                        0.15 + 0.70 * hash21(cid + float2(29.1, 17.9))
                    );
                    float2 diff = nb + pt - cellF;
                    float d = length(diff);
                    if (d < f1) {
                        f2 = f1;
                        f1 = d;
                    } else if (d < f2) {
                        f2 = d;
                    }
                }
            }
            float edgeDist = f2 - f1;
            float jag = (valueNoise2D(qUv * 9.5 + float2(faceSeed, faceSeed * 0.5)) - 0.5) * 0.16;

            float reach = lerp(0.18, 0.86, stageT) + jag;
            float crackWidth = lerp(0.055, 0.165, stageT);
            float cellMask = step(edgeDist, crackWidth) * step(distC, reach);

            // Primary jagged fissures radiating from impact center
            float spokeWave = abs(sin(ang * 2.5 + jag * 6.5 + float(inp.normalIdx) * 0.95));
            float spokeMask = step(spokeWave, lerp(0.075, 0.24, stageT)) * step(distC, lerp(0.20, 0.78, stageT) + jag);

            // Chipped central fracture hollows in late stages (stages 5..=9)
            float chipMask = (stage >= 5.0)
                ? step(f1, lerp(0.04, 0.26, (stage - 4.0) / 5.0)) * step(distC, lerp(0.14, 0.44, (stage - 4.0) / 5.0))
                : 0.0;

            float crackMask = saturate(max(max(cellMask, spokeMask), chipMask));
            float rimMask = saturate(step(edgeDist, crackWidth + 0.055) * step(distC, reach) * (1.0 - crackMask));

            // Subtle stress darkening + strike flash + crisp deep cracks with chiseled light rim
            albedo *= lerp(1.0, 0.86, stageT * 0.48) * (1.0 + uFrame.miningBoxMax.w * 0.09);
            if (crackMask > 0.5) {
                albedo *= lerp(0.18, 0.05, stageT);
                roughness = 0.96;
                microAo *= 0.22;
                emissive *= 0.20;
            } else if (rimMask > 0.5) {
                albedo *= 1.16;
                roughness = max(roughness, 0.85);
            }
        }
    }

    // Strict underground skylight gating:
    // Sealed deep caves (e.g. Y = -287) have skyVis == 0 -> sunSkyGate == 0 -> ZERO sunlight,
    // ZERO specular, ZERO GI/ambient leak, ZERO god rays, and ZERO sky haze!
    // Outdoors, soft `pow(rawSky, 1.35)` keeps arches, overhangs & tree glades luminous and airy!
    float rawSky = clamp(inp.skyVis, 0.0, 1.0);
    float sunSkyGate = smoothstep(0.03, 0.22, rawSky);
    float skyFactor = pow(rawSky, 1.35);

    // L3: Shoreline wetness & caustics gated strictly by REAL water adjacency flags (never hardcoded y ~ 16!)
    float wetMask = 0.0;
    if (shaderTier >= 1.5 && !isFoliage && !isCutout && emissive < 0.02) {
        float isVertical = 1.0 - step(0.5, abs(geomN.y));
        float bankWet = (isWetBank ? isVertical : 0.0) * smoothstep(0.10, 0.45, skyFactor);
        float bedWet = (isSubmerged ? 1.0 : 0.0) * smoothstep(0.14, 0.48, skyFactor);
        float camWet = (underwater > 0.01)
            ? smoothstep(uFrame.cameraPos.y + 0.55, uFrame.cameraPos.y + 0.05, inp.worldPos.y) * underwater
            : 0.0;
        float wetNoise = 0.86 + 0.14 * valueNoise2D(inp.worldPos.xz * 2.2 + inp.worldPos.y * 1.4);
        wetMask = saturate(max(max(bankWet, bedWet), camWet) * wetNoise);
        if (wetMask > 0.01) {
            albedo *= lerp(1.0, 0.58, wetMask * 0.82);
            roughness = lerp(roughness, 0.14, wetMask * 0.88);
        }
    }

    float daylight = smoothstep(-0.10, 0.14, L.y);
    float night = smoothstep(0.06, -0.14, L.y);
    float3 sunColor = evalNaturalSunColor(L.y);
    // True 3.5:1 Luminous Daylight: crisp bright warm-white sun (~2.45 linear at daytime)
    // paired with cool airy sky-blue hemisphere shadows (never orange neon, never muddy black!)
    float3 sunRadiance = sunColor * (0.91 * sunIntensity) * daylight;

    float geomShadow = (sunSkyGate > 0.001)
        ? sampleBlendedCascadedShadow(inp.worldPos, geomN, L, inp.clipPos.xy, isCutout, shadowTier)
        : 0.0;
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

    // Deep dimensional crevice contact darkening on Voxel AO corners (extra crisp on Ultra shadows!)
    float creviceMin = (shadowTier >= 3.5) ? 0.58 : 0.68;
    float creviceContact = lerp(creviceMin, 1.0, smoothstep(0.24, 0.82, inp.ao));
    float sunVis = geomShadow * cloudShadow;
    float shadow = sunVis * lerp(0.86, 1.0, creviceContact) * sunSkyGate;

    // Direct Cook-Torrance GGX PBR lighting + Wrap Diffuse for lush translucent foliage!
    float3 directLight;
    if (isCutout) {
        directLight = albedo * sunRadiance * (0.54 + 0.46 * abs(dot(N, L))) * shadow;
    } else if (isFoliage) {
        float ndotlWrap = saturate((dot(N, L) + 0.44) / 1.44);
        directLight = albedo * sunRadiance * ndotlWrap * shadow;
    } else {
        directLight = evalDirectPBR(N, V, L, albedo, roughness, metallic, sunRadiance * shadow);
    }

    if (night > 0.01 && rawSky > 0.01) {
        float3 moonDir = normalize(-L);
        float moonNdotL = max(dot(N, moonDir), 0.0);
        directLight += albedo * float3(0.13, 0.20, 0.36) * moonNdotL * night * (rawSky * rawSky);
    }

    // Translucent Backlit Foliage Subsurface Scattering (prevents dark black backlit tree silhouettes!)
    float3 sssContrib = float3(0.0, 0.0, 0.0);
    if (isFoliage && sunSkyGate > 0.001) {
        float backlit = pow(saturate(dot(V, -L)), 2.6);
        float edgeTrans = saturate((dot(geomN, -L) + 0.55) / 1.55) * 0.22;
        float sssLit = (0.28 + 0.52 * sunVis) * sunSkyGate * daylight;
        sssContrib = albedo * sunColor * (backlit * 1.15 + edgeTrans) * sssLit * (0.85 + 0.35 * sunIntensity * 0.35);
    }

    // Crisp warm-sun vs cool cerulean-sky hemisphere separation:
    // keeps shaded stone joints, chapel overhangs & forest glades dimensional & velvet-rich,
    // while sealed deep caves (skyFactor == 0) stay genuinely pitch-dark!
    float hemi = N.y * 0.5 + 0.5;
    float3 skyDomeDay = float3(0.27, 0.43, 0.69);
    float3 skyDomeNight = float3(0.020, 0.034, 0.070);
    float3 skyFill = lerp(skyDomeNight, skyDomeDay, daylight) * lerp(0.74, 1.0, cloudShadow) * skyFactor;

    float3 groundBounce;
    if (shaderTier >= 0.5) {
        float meadowMix = saturate(0.35 + 0.65 * fbm2D(inp.worldPos.xz * 0.042));
        float3 warmEarthBounce = float3(0.20, 0.17, 0.12);
        float3 freshMeadowBounce = float3(0.15, 0.21, 0.12);
        float antiSolar = saturate(dot(N, -L) * 0.25 + 0.75);
        float3 bounceDay = lerp(warmEarthBounce, freshMeadowBounce, meadowMix * 0.55)
                         * lerp(float3(1.0, 1.0, 1.0), sunColor, 0.55)
                         * lerp(0.65, 1.0, cloudShadow)
                         * antiSolar;
        groundBounce = lerp(float3(0.010, 0.016, 0.032), bounceDay, daylight) * skyFactor;
    } else {
        groundBounce = lerp(float3(0.010, 0.016, 0.032), float3(0.18, 0.17, 0.13), daylight) * skyFactor;
    }
    float3 caveFloor = float3(0.0018, 0.0020, 0.0028);

    float faceShade = isCutout ? 0.98 : ((abs(geomN.x) > 0.5) ? 0.90 : ((abs(geomN.z) > 0.5) ? 0.94 : ((geomN.y < -0.5) ? 0.80 : 1.0)));
    float combinedAo = lerp(1.0, inp.ao, uFrame.params.y * 0.95) * lerp(0.48, 1.0, microAo) * lerp(0.84, 1.0, creviceContact);

    float3 ambient = (caveFloor + lerp(groundBounce, skyFill, hemi)) * faceShade * combinedAo;

    // Physically grounded matte dielectrics: suppress indirect sky gloss on rough dry surfaces
    // (roughness > 0.65) so grass, dirt, bark & matte stone never look wet or plastic!
    float3 reflDir = reflect(-V, N);
    float matteDamp = 1.0 - smoothstep(0.58, 0.86, roughness);
    float wetFresnel = wetMask * (0.04 + 0.96 * pow(1.0 - max(dot(N, V), 0.0), 5.0));
    float reflStrength = lerp(0.028 * matteDamp * matteDamp, 0.78, metallic) + wetFresnel * 0.28;
    float3 envRefl = float3(0.0, 0.0, 0.0);
    if (reflStrength > 0.002 && skyFactor > 0.01 && roughness < 0.94) {
        envRefl = evalPhysicalSkyHDR(reflDir, L) * skyFactor * (1.0 - roughness) * reflStrength * combinedAo;
    }

    float3 color = albedo * (1.0 - metallic * 0.75) * ambient + directLight + sssContrib + envRefl;

    // Crisp Dual-Layer Animated Underwater Caustics on submerged pond beds & walls
    // (visible BOTH when swimming underwater AND gazing through shallow open-sky pond water!
    // Strictly gated by `sunSkyGate > 0.01` so sealed caves stay 100% pitch-dark!)
    if (shaderTier >= 0.5 && daylight > 0.02 && sunSkyGate > 0.01) {
        float camSubmerge = (underwater > 0.01)
            ? smoothstep(uFrame.cameraPos.y + 1.4, uFrame.cameraPos.y + 0.1, inp.worldPos.y) * underwater
            : 0.0;
        float pondSubmerge = isSubmerged
            ? (smoothstep(0.20, 0.54, skyFactor) * (1.0 - smoothstep(18.0, 52.0, camDist)) * 0.72)
            : 0.0;
        float caustMask = max(camSubmerge, pondSubmerge);
        if (caustMask > 0.01) {
            float caustFace = saturate(N.y * 0.65 + 0.35);
            float caust = evalUnderwaterCaustics(inp.worldPos, L, t);
            float caustVis = lerp(0.24, 1.0, geomShadow * cloudShadow) * skyFactor * caustMask * caustFace;
            color += albedo * float3(0.32, 0.94, 1.04) * sunColor * caust * caustVis * daylight * 1.15;
        }
    }

    // Real-Time Dynamic Warm Point Lights (calm candle-amber glow; L4: strictly zero back-facing wall bleed!)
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
        float ndotl = dot(geomN, lDir);
        if (!isFoliage && !isCutout && ndotl <= 0.0) {
            continue;
        }
        float normDist = dist / radius;
        float atten = pow(saturate(1.0 - normDist * normDist), 2.0) / (1.0 + 0.42 * distSq);
        float flicker = 0.975 + 0.025 * sin(t * 5.2 + lPos.x * 1.9 + lPos.z * 2.7);
        // Refine emitter tint toward warm natural candle-amber (1.0, 0.72, 0.42)
        float3 candleTint = lerp(uFrame.lights[i].colorIntensity.rgb, float3(1.0, 0.72, 0.42), 0.65);
        float3 lRad = candleTint * (uFrame.lights[i].colorIntensity.w * 0.58) * flicker * atten;

        float3 pbrL = evalDirectPBR(N, V, lDir, albedo, roughness, metallic, lRad);
        float wrapBounce = isFoliage
            ? (saturate((ndotl + 0.42) / 1.42) * 0.18)
            : (saturate((ndotl + 0.16) / 1.16) * smoothstep(0.0, 0.22, ndotl) * 0.16);
        color += (pbrL + albedo * lRad * wrapBounce) * lerp(0.45, 1.0, combinedAo);
    }

    // Crisp Jewel-Like Warm Candle-Amber Emissive Core (tight subtle optical bloom halo, zero pink blob!)
    if (emissive > 0.02) {
        float pulse = 0.96 + 0.04 * sin(t * 4.0 + inp.worldPos.x * 1.3);
        color += albedo * float3(3.4, 2.35, 1.15) * emissive * pulse;
    }

    // Air Volumetric Sun Shafts & Aerial Perspective Fog (strictly cave-safe!)
    float airWeight = 1.0 - underwater;
    if (airWeight > 0.01) {
        if (sunSkyGate > 0.001) {
            float3 shafts = evalGodRaysHDR(
                uFrame.cameraPos.xyz,
                inp.worldPos,
                L,
                inp.clipPos.xy,
                uFrame.params.z,
                shaderTier,
                shadowTier,
                cloudTier
            );
            color += shafts * skyFactor * sunSkyGate * airWeight;
        }

        float fogStart = uFrame.skyZenith.w * 1.24;
        float fogEnd = uFrame.skyHorizon.w;
        float fogT = smoothstep(fogStart, fogEnd, camDist);
        float totalFog = clamp(fogT * 0.92, 0.0, 0.92) * airWeight;
        if (totalFog > 0.002) {
            float3 outdoorFog = (shaderTier >= 1.5) ? evalAerialHazeHDR(-V, L) : evalPhysicalSkyHDR(-V, L);
            float3 caveMist = float3(0.0016, 0.0020, 0.0032);
            float3 fogColor = lerp(caveMist, outdoorFog, sunSkyGate);
            color = lerp(color, fogColor, totalFog);
        }
    }

    // Inside-Cloud Mist + True Underwater Vision Exponential Fog & Absorption
    color = applyInsideCloudFogTiered(color, uFrame.cameraPos.xyz, -V, camDist, L, t, cloudTier);
    color = applyUnderwaterFog(color, -V, camDist, L, t, underwater);

    return float4(color, 1.0);
}
