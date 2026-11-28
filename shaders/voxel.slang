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
    uint flags     = (meta >> 21u) & 7u;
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

    outv.clipPos   = mul(uFrame.viewProj, float4(worldPos, 1.0));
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

    // Low tier: Near cascade only (smoothly fades out past Near cascade boundary)
    if (shadowTier < 1.5) {
        if (inNearDepth && edge < 0.48) {
            float sNear = sampleCascadePCF4(uShadowNear, uFrame.lightViewProjNear, biasedNear, screenPos, 1.75, depthBiasNear);
            float fadeT = smoothstep(0.38, 0.48, edge);
            return lerp(sNear, 1.0, fadeT);
        }
        return 1.0;
    }

    if (inNearDepth && edge < 0.36) {
        return sampleCascadeTiered(uShadowNear, uFrame.lightViewProjNear, biasedNear, screenPos, nearSpread, depthBiasNear, shadowTier);
    } else if (inNearDepth && edge < 0.48) {
        float sNear = sampleCascadeTiered(uShadowNear, uFrame.lightViewProjNear, biasedNear, screenPos, nearSpread, depthBiasNear, shadowTier);
        float sFar  = sampleCascadeTiered(uShadowFar,  uFrame.lightViewProjFar,  biasedFar,  screenPos, farSpread,  depthBiasFar,  shadowTier);
        float blendT = smoothstep(0.36, 0.48, edge);
        return lerp(sNear, sFar, blendT);
    } else {
        return sampleCascadeTiered(uShadowFar, uFrame.lightViewProjFar, biasedFar, screenPos, farSpread, depthBiasFar, shadowTier);
    }
}

// Quality-tiered Volumetric Sun Shafts (God Rays): 6 steps on Standard, 12 steps on Cinematic!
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
    float g = 0.72;
    float g2 = g * g;
    float phase = (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * cosTheta, 0.055), 1.5));
    phase = clamp(phase, 0.02, 2.25);

    int steps = (shaderTier >= 1.5) ? 12 : 6;
    float stepLen = marchDist / float(steps);
    float jitter = interleavedGradientNoise(screenPos);
    float accum = 0.0;

    for (int i = 0; i < steps; i++) {
        float d = (float(i) + jitter) * stepLen;
        float3 samplePos = camPos + rayDir * d;
        float vis = (shadowTier < 1.5 || d < uFrame.cloudParams.w * 0.92)
            ? sampleShadowFast(uShadowNear, uFrame.lightViewProjNear, samplePos)
            : sampleShadowFast(uShadowFar,  uFrame.lightViewProjFar,  samplePos);
        float cloudVis = sampleRealCloudShadowTiered(
            samplePos,
            sunDir,
            uFrame.cameraPos.w,
            uFrame.cloudParams.x,
            uFrame.cloudParams.y,
            uFrame.cloudParams.z,
            cloudTier
        );
        float heightDensity = exp(-max(samplePos.y - 16.0, 0.0) * 0.048);
        accum += vis * cloudVis * heightDensity;
    }

    float tierScale = (shaderTier >= 1.5) ? 1.0 : 0.72;
    float density = (accum / float(steps)) * (marchDist / 58.0);
    float daylight = smoothstep(-0.08, 0.14, sunDir.y);
    float3 sunTrans = evalSunTransmittance(sunDir.y);
    float3 shaftTint = sunTrans * float3(1.88, 1.38, 0.64);
    return shaftTint * density * phase * strength * daylight * 0.56 * tierScale;
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    float3 arrayUv = float3(inp.uv, float(inp.tileIdx));
    float4 albedoSample = uAlbedoArray.Sample(arrayUv);
    bool isFoliage = (inp.flags & 2u) != 0u;
    bool isCutout  = (inp.flags & 4u) != 0u;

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
        float normalStrength = (1.0 - smoothstep(normalMaxDist * 0.45, normalMaxDist, camDist)) * 0.82;
        nTex.xy *= normalStrength;
        N = normalize(T * nTex.x + B * nTex.y + geomN * max(nTex.z, 0.2));
    }

    float3 albedo = albedoSample.rgb;
    float3 L = normalize(uFrame.sunDir.xyz);
    float sunIntensity = uFrame.sunDir.w;
    float t = uFrame.cameraPos.w;
    float underwater = uFrame.postParams.w;

    // World-space organic variation (breaks wallpaper tiling on grass, stone & foliage)
    if (inp.tileIdx == 0u || inp.tileIdx == 1u || inp.tileIdx == 2u || inp.tileIdx == 16u) {
        float macro = fbm2D(inp.worldPos.xz * 0.052);
        float micro = valueNoise2D(inp.worldPos.xz * 0.30);
        float3 mossTint = float3(0.76, 0.95, 0.72);
        float3 goldTint = float3(1.10, 0.94, 0.64);
        float3 coolTint = float3(0.66, 0.82, 0.74);
        albedo *= lerp(coolTint, lerp(mossTint, goldTint, macro), 0.38 + 0.62 * micro);
    } else if (inp.tileIdx == 3u || inp.tileIdx == 17u) {
        float w1 = fbm2D(inp.worldPos.xy * 0.18 + inp.worldPos.zy * 0.18);
        float w2 = valueNoise2D(inp.worldPos.xz * 0.35 + inp.worldPos.y * 0.25);
        albedo *= lerp(0.76, 1.14, w1 * 0.7 + w2 * 0.3);
    } else if (isFoliage && !isCutout) {
        float leafVar = fbm2D(inp.worldPos.xz * 0.14 + inp.worldPos.y * 0.09);
        albedo *= lerp(0.80, 1.22, leafVar);
    }

    // Strict underground skylight gating:
    // Sealed deep caves (e.g. Y = -287) have skyVis == 0 -> sunSkyGate == 0 -> ZERO sunlight,
    // ZERO specular, ZERO GI/ambient leak, ZERO god rays, and ZERO sky haze!
    float rawSky = clamp(inp.skyVis, 0.0, 1.0);
    float sunSkyGate = smoothstep(0.03, 0.22, rawSky);
    float skyFactor = pow(rawSky, 1.85);

    // Subtle Shoreline Wetness Darkening & Specular Gloss on Cinematic tier only
    float wetMask = 0.0;
    if (shaderTier >= 1.5 && !isFoliage && !isCutout && emissive < 0.02) {
        float isVertical = 1.0 - step(0.5, abs(geomN.y));
        float bankWet = isVertical
            * smoothstep(16.24, 15.86, inp.worldPos.y)
            * smoothstep(13.8, 15.0, inp.worldPos.y)
            * smoothstep(0.16, 0.50, skyFactor);
        float bedWet = smoothstep(15.96, 15.82, inp.worldPos.y)
            * smoothstep(0.22, 0.55, skyFactor);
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
    float3 sunTrans = evalSunTransmittance(L.y);
    float3 sunRadiance = sunTrans * float3(2.15, 1.88, 1.52) * sunIntensity * daylight;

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

    // Subtle crevice contact darkening on Voxel AO corners (extra crisp on Ultra shadows!)
    float creviceMin = (shadowTier >= 3.5) ? 0.68 : 0.76;
    float creviceContact = lerp(creviceMin, 1.0, smoothstep(0.24, 0.82, inp.ao));
    float shadow = geomShadow * cloudShadow * lerp(0.88, 1.0, creviceContact) * sunSkyGate;

    // Direct Cook-Torrance GGX PBR lighting (strictly gated by sunSkyGate so caves stay pitch-dark!)
    float3 directLight = isCutout
        ? (albedo * sunRadiance * (0.48 + 0.52 * abs(dot(N, L))) * shadow)
        : evalDirectPBR(N, V, L, albedo, roughness, metallic, sunRadiance * shadow);

    if (night > 0.01 && rawSky > 0.01) {
        float3 moonDir = normalize(-L);
        float moonNdotL = max(dot(N, moonDir), 0.0);
        directLight += albedo * float3(0.14, 0.22, 0.40) * moonNdotL * night * (rawSky * rawSky);
    }

    // Foliage Subsurface Scattering (strictly gated by sunSkyGate)
    float3 sssContrib = float3(0.0, 0.0, 0.0);
    if (isFoliage && sunSkyGate > 0.001) {
        float backlit = pow(saturate(dot(V, -L)), 2.6);
        float wrap = saturate((dot(geomN, L) + 0.65) / 1.65);
        float sssShadow = lerp(0.24, 1.0, geomShadow * cloudShadow) * sunSkyGate;
        sssContrib = albedo * sunRadiance * (backlit * 0.85 + wrap * 0.24) * sssShadow;
    }

    // Propagated 3D Skylight Hemisphere Ambient + Warm Sunlit Ground-Bounce GI
    // Strictly scaled by skyFactor so deep sealed caves have ZERO skylight or GI leak!
    float hemi = N.y * 0.5 + 0.5;
    float3 skyTopCol = evalPhysicalSkyHDR(float3(0.0, 0.85, 0.1), L);
    float3 skySideCol = evalPhysicalSkyHDR(normalize(float3(N.x, 0.22, N.z)), L);
    float3 skyFill = lerp(skySideCol, skyTopCol, hemi) * (0.24 + 0.14 * daylight) * skyFactor;

    float3 groundBounce;
    if (shaderTier >= 0.5) {
        float meadowMix = saturate(0.35 + 0.65 * fbm2D(inp.worldPos.xz * 0.042));
        float3 warmOchreBounce = float3(0.195, 0.148, 0.082);
        float3 emeraldMeadowBounce = float3(0.105, 0.192, 0.088);
        float antiSolar = saturate(dot(N, -L) * 0.40 + 0.60);
        float3 sunBounceTint = lerp(float3(0.55, 0.62, 0.78), sunTrans * 1.48, daylight);
        groundBounce = lerp(warmOchreBounce, emeraldMeadowBounce, meadowMix)
                     * sunBounceTint
                     * (0.26 + 0.74 * daylight)
                     * lerp(0.48, 1.0, cloudShadow)
                     * antiSolar
                     * skyFactor;
    } else {
        groundBounce = float3(0.10, 0.11, 0.08) * (0.25 + 0.75 * daylight) * skyFactor;
    }
    float3 caveFloor = float3(0.0018, 0.0020, 0.0028);

    float faceShade = isCutout ? 0.96 : ((abs(geomN.x) > 0.5) ? 0.88 : ((abs(geomN.z) > 0.5) ? 0.94 : ((geomN.y < -0.5) ? 0.76 : 1.0)));
    float combinedAo = lerp(1.0, inp.ao, uFrame.params.y) * lerp(0.58, 1.0, microAo) * lerp(0.84, 1.0, creviceContact);

    float3 ambient = (caveFloor + lerp(groundBounce, skyFill, hemi)) * faceShade * combinedAo;
    float3 reflDir = reflect(-V, N);
    float wetFresnel = wetMask * (0.04 + 0.96 * pow(1.0 - max(dot(N, V), 0.0), 5.0));
    float reflStrength = lerp(0.04, 0.85, metallic) + wetFresnel * 0.30;
    float3 envRefl = evalPhysicalSkyHDR(reflDir, L) * skyFactor * (1.0 - roughness) * reflStrength * combinedAo;

    float3 color = albedo * (1.0 - metallic * 0.75) * ambient + directLight + sssContrib + envRefl;

    // Animated Sunlit Underwater Caustics (Standard/Cinematic only, strictly gated by sunSkyGate)
    if (shaderTier >= 0.5 && underwater > 0.01 && daylight > 0.02 && sunSkyGate > 0.01) {
        float submergeMask = smoothstep(uFrame.cameraPos.y + 1.4, uFrame.cameraPos.y + 0.1, inp.worldPos.y);
        float caustFace = saturate(N.y * 0.65 + 0.35);
        float caust = evalUnderwaterCaustics(inp.worldPos, L, t);
        float caustVis = lerp(0.28, 1.0, geomShadow * cloudShadow) * skyFactor * submergeMask * caustFace;
        color += albedo * float3(0.32, 0.96, 1.05) * sunTrans * caust * caustVis * daylight * underwater * 1.45;
    }

    // Real-Time Dynamic Warm Point Lights (Amber Lantern & Stone Lantern Post — rich warm cave glow!)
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
        float atten = pow(saturate(1.0 - normDist * normDist), 1.85) / (1.0 + 0.28 * distSq);
        float flicker = 0.965 + 0.035 * sin(t * 5.6 + lPos.x * 1.9 + lPos.z * 2.7);
        float3 lRad = uFrame.lights[i].colorIntensity.rgb * uFrame.lights[i].colorIntensity.w * flicker * atten;

        float3 pbrL = evalDirectPBR(N, V, lDir, albedo, roughness, metallic, lRad);
        float wrapBounce = saturate((dot(geomN, lDir) + 0.48) / 1.48) * 0.26;
        color += (pbrL + albedo * lRad * wrapBounce) * lerp(0.42, 1.0, combinedAo);
    }

    // Blazing HDR Emissive Core (Amber Lantern & Lantern Post)
    if (emissive > 0.02) {
        float pulse = 0.95 + 0.05 * sin(t * 4.2 + inp.worldPos.x * 1.3);
        color += albedo * float3(6.8, 3.6, 1.05) * emissive * pulse;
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

        float fogStart = uFrame.skyZenith.w * 1.28;
        float fogEnd = uFrame.skyHorizon.w;
        float fogT = smoothstep(fogStart, fogEnd, camDist);
        float heightMist = exp(-max(inp.worldPos.y - 16.0, 0.0) * 0.018);
        float forestMist = (shaderTier >= 0.5)
            ? (1.0 - exp(-camDist * 0.0042)) * 0.20 * daylight * skyFactor * (0.45 + 0.55 * heightMist)
            : 0.0;
        float totalFog = clamp(max(fogT * 0.94, forestMist), 0.0, 0.94) * airWeight;

        float3 outdoorFog = (shaderTier >= 1.5) ? evalAerialHazeHDR(-V, L) : evalPhysicalSkyHDR(-V, L);
        float3 caveMist = float3(0.0016, 0.0020, 0.0032);
        float3 fogColor = lerp(caveMist, outdoorFog, sunSkyGate);
        color = lerp(color, fogColor, totalFog);
    }

    // Inside-Cloud Mist + True Underwater Vision Exponential Fog & Absorption
    color = applyInsideCloudFogTiered(color, uFrame.cameraPos.xyz, -V, camDist, L, t, cloudTier);
    color = applyUnderwaterFog(color, -V, camDist, L, t, underwater);

    return float4(color, 1.0);
}
