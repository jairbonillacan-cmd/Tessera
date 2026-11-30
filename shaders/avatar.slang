// Devand Engine - Skinned 64x64 Pixel-Art Explorer & Real 32x32 PBR Textured Held Blocks Shader (Linear HDR!)
// Features:
// - 52-byte `AvatarVertex` (`pos`, `normal`, `uv`, `color`, `texLayer`):
//   - `texLayer >= -0.5`: Real 32x32 PBR Held Voxel Blocks, Sculpted Composites, Lanterns & Cutout Flora
//     (`uAlbedoArray` + `uNormalArray` via ddx/ddy cotangent TBN + `uMaterialArray` roughness/metallic/ao/emissive!)
//   - `-1.5 <= texLayer < -0.5`: Crisp nearest-filtered 64x64 Pixel-Art Player Skin (`uSkinTex` @ binding 6)
//   - `texLayer < -1.5`: Solid metallic/accent geometry (lantern bail, bronze clasps, etc.)
// - Full 2-Cascade Rotated Weighted Poisson World Shadows (`uShadowNear` + `uShadowFar`)
// - Synced 1:1 with `voxel.slang` 3.5:1 Luminous Natural Daylight (bright neutral-warm sun vs cool airy sky shadows!)
// - Strict Pitch-Black Deep Cave Compliance (`playerSkyLight == 0` -> dark unless near/holding a Lantern)
import common;

[[vk::binding(0, 0)]] ConstantBuffer<FrameUniforms> uFrame;
[[vk::binding(1, 0)]] Sampler2DArray uAlbedoArray;
[[vk::binding(2, 0)]] Sampler2D uShadowNear;
[[vk::binding(3, 0)]] Sampler2D uShadowFar;
[[vk::binding(4, 0)]] Sampler2DArray uNormalArray;
[[vk::binding(5, 0)]] Sampler2DArray uMaterialArray;
[[vk::binding(6, 0)]] Sampler2D uSkinTex;

struct ChunkPush {
    float4 chunkOrigin; // w > 0.5 => first-person foreground viewmodel
};
[[vk::push_constant]] ChunkPush uPush;

struct VSInput {
    [[vk::location(0)]] float3 pos      : POSITION;
    [[vk::location(1)]] float3 normal   : NORMAL;
    [[vk::location(2)]] float2 uv       : TEXCOORD0;
    [[vk::location(3)]] float4 color    : COLOR0;
    [[vk::location(4)]] float  texLayer : TEXCOORD1;
};

struct VSOutput {
    float4 clipPos  : SV_Position;
    float3 worldPos : TEXCOORD0;
    float3 normal   : TEXCOORD1;
    float2 uv       : TEXCOORD2;
    float4 color    : COLOR0;
    float  texLayer : TEXCOORD3;
};

[shader("vertex")]
VSOutput vsMain(VSInput inp) {
    VSOutput outv;
    outv.clipPos  = mul(uFrame.viewProj, float4(inp.pos, 1.0));
    outv.worldPos = inp.pos;
    outv.normal   = inp.normal;
    outv.uv       = inp.uv;
    outv.color    = inp.color;
    outv.texLayer = inp.texLayer;
    return outv;
}

// 2-cascade blended shadow sampling matching `voxel.slang`
float sampleAvatarCascadedShadow(
    float3 worldPos,
    float3 geomNormal,
    float3 sunDir,
    float2 screenPos,
    float shadowTier
) {
    if (shadowTier < 0.5) {
        return 1.0;
    }
    float ndotl = dot(geomNormal, sunDir);
    if (ndotl <= 0.0) {
        return 0.0;
    }
    float cosTheta = saturate(ndotl);
    float sinTheta = sqrt(max(1.0 - cosTheta * cosTheta, 0.0));

    float nearSpread = (shadowTier >= 3.5) ? 1.55 : 1.85;
    float farSpread  = (shadowTier >= 3.5) ? 2.10 : 2.35;

    float normOffNear   = 0.022 + 0.030 * sinTheta;
    float normOffFar    = 0.052 + 0.082 * sinTheta;
    float depthBiasNear = 0.00052 + 0.00052 * (1.0 - cosTheta);
    float depthBiasFar  = 0.00088 + 0.00095 * (1.0 - cosTheta);

    float3 biasedNear = worldPos + geomNormal * normOffNear;
    float3 biasedFar  = worldPos + geomNormal * normOffFar;

    float4 nearClip = mul(uFrame.lightViewProjNear, float4(biasedNear, 1.0));
    float3 nearNdc  = nearClip.xyz / nearClip.w;
    float2 nearUv   = nearNdc.xy * 0.5 + 0.5;
    float edge      = max(abs(nearUv.x - 0.5), abs(nearUv.y - 0.5));
    bool inNearDepth = (nearNdc.z >= 0.0 && nearNdc.z <= 1.0);

    float invShadowRes = (uFrame.postParams.y > 0.00001) ? uFrame.postParams.y : (1.0 / 2048.0);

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

// Screen-space cotangent perturbation for arbitrarily rotated 32x32 PBR held blocks
float3 perturbNormalCotangent(float3 geomN, float3 worldPos, float2 uv, float3 nTex, float strength) {
    float3 dp1  = ddx(worldPos);
    float3 dp2  = ddy(worldPos);
    float2 duv1 = ddx(uv);
    float2 duv2 = ddy(uv);

    float3 dp2perp = cross(dp2, geomN);
    float3 dp1perp = cross(geomN, dp1);
    float3 T = dp2perp * duv1.x + dp1perp * duv2.x;
    float3 B = dp2perp * duv1.y + dp1perp * duv2.y;

    float maxSq = max(dot(T, T), dot(B, B));
    if (maxSq < 1e-8) {
        return geomN;
    }
    float invMax = rsqrt(maxSq);
    float3 tN = T * invMax;
    float3 bN = B * invMax;
    float3 m = float3(nTex.x * strength, nTex.y * strength, max(nTex.z, 0.25));
    return normalize(tN * m.x + bN * m.y + geomN * m.z);
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    float3 geomN = normalize(inp.normal);
    float3 N = geomN;
    float3 toCam = uFrame.cameraPos.xyz - inp.worldPos;
    float camDist = length(toCam);
    float3 V = toCam / max(camDist, 0.0001);
    float3 L = normalize(uFrame.sunDir.xyz);
    float sunIntensity = uFrame.sunDir.w;
    float t = uFrame.cameraPos.w;
    float underwater = uFrame.postParams.w;

    float shaderTier = uFrame.qualityParams.x;
    float shadowTier = uFrame.qualityParams.y;
    float cloudTier  = uFrame.qualityParams.z;

    // Decode optional per-item skylight packed into `texLayer` for ground DroppedItemVisuals (L6)
    float rawLayer = inp.texLayer;
    float playerSky = clamp(uFrame.qualityParams.w, 0.0, 1.0);
    if (rawLayer >= 255.5) {
        int enc = int(round(rawLayer)) - 256;
        int skyU4 = enc / 256;
        rawLayer = float(enc % 256);
        playerSky = clamp(float(skyU4) / 15.0, 0.0, 1.0);
    } else if (rawLayer <= -9.5) {
        int skyU4 = int(round(-rawLayer - 10.0));
        rawLayer = -2.0;
        playerSky = clamp(float(skyU4) / 15.0, 0.0, 1.0);
    }

    // Strict underground skylight gating so Explorer & held items stay 100% pitch-black inside
    // sealed deep caves (Y = -287) unless illuminated by a held or nearby Amber Lantern!
    float sunSkyGate = smoothstep(0.02, 0.20, playerSky);
    float skyAmbGate = pow(playerSky, 1.50);

    float3 albedo    = inp.color.rgb;
    float  roughness = 0.84;
    float  metallic  = 0.00;
    float  microAo   = 1.00;
    float  emissive  = 0.00;
    bool   isFoliage    = false;
    bool   isCutout     = false;
    bool   isVoxelBlock = (rawLayer >= -0.5);
    bool   isSkinMesh   = (!isVoxelBlock && rawLayer >= -1.5);
    bool   isFirstPerson = (uPush.chunkOrigin.w > 0.5);

    if (isVoxelBlock) {
        // Real 32x32 PBR Voxel Block, Sculpted Composite, Lantern, or Botanical Flora Sprite!
        float layerIdx = round(rawLayer);
        float3 arrayUv = float3(inp.uv, layerIdx);
        float4 albedoSample = uAlbedoArray.Sample(arrayUv);
        if (albedoSample.a < 0.45) {
            discard;
        }
        albedo = albedoSample.rgb * inp.color.rgb;

        float4 matSample = uMaterialArray.Sample(arrayUv);
        roughness = clamp(matSample.r, 0.08, 1.0);
        metallic  = matSample.g;
        microAo   = matSample.b;
        emissive  = max(matSample.a, max(inp.color.a, 0.0));

        uint tileId = uint(layerIdx + 0.5);
        isCutout  = (tileId == 13u || tileId == 14u || tileId == 15u || tileId == 18u);
        isFoliage = isCutout || (tileId == 8u || tileId == 9u || tileId == 11u || tileId == 12u);

        if (!isCutout && camDist < 24.0) {
            float3 nTex = uNormalArray.Sample(arrayUv).xyz * 2.0 - 1.0;
            N = perturbNormalCotangent(geomN, inp.worldPos, inp.uv, nTex, 0.55);
        }
    } else if (rawLayer >= -1.5) {
        // Crisp nearest-filtered 64x64 Pixel-Art Player Skin (`uSkinTex` @ binding 6)
        float4 skinSample = uSkinTex.Sample(inp.uv);
        if (skinSample.a < 0.45) {
            discard;
        }
        albedo = skinSample.rgb * inp.color.rgb;
        float rawMat = inp.color.a;
        emissive = max(rawMat, 0.0);
        if (rawMat < -0.50) {
            float metalT = saturate((-rawMat - 0.50) * 2.0);
            metallic  = lerp(0.42, 0.86, metalT);
            roughness = lerp(0.46, 0.22, metalT);
        } else if (rawMat < -0.005) {
            float glossT = saturate(-rawMat * 2.0);
            roughness = lerp(0.76, 0.28, glossT);
            metallic  = 0.02;
        }
    } else {
        // Solid metallic / accent geometry (e.g. lantern wrought-iron bail handle, bronze clasp)
        float rawMat = inp.color.a;
        emissive = max(rawMat, 0.0);
        if (rawMat < -0.50) {
            float metalT = saturate((-rawMat - 0.50) * 2.0);
            metallic  = lerp(0.45, 0.88, metalT);
            roughness = lerp(0.44, 0.22, metalT);
        } else if (rawMat < -0.005) {
            float glossT = saturate(-rawMat * 2.0);
            roughness = lerp(0.74, 0.20, glossT);
            metallic  = 0.02;
        }
    }

    // Synced 1:1 with `voxel.slang` True 3.5:1 Luminous Natural Daylight:
    // Crisp bright warm-white sun (~2.45 linear) paired with cool airy sky-blue shadows!
    float daylight = smoothstep(-0.10, 0.14, L.y);
    float night    = smoothstep(0.06, -0.14, L.y);
    float3 sunColor = evalNaturalSunColor(L.y);
    float3 sunRad   = sunColor * (0.91 * sunIntensity) * daylight;

    // Smooth player-body shadow evaluation for 1st-person viewmodel eliminates near-eye jagged
    // shadow bands on sleeves/fingers while still dimming cleanly under tree canopies & bridges!
    float3 shadowPos = isFirstPerson ? (uFrame.cameraPos.xyz - float3(0.0, 0.25, 0.0)) : inp.worldPos;
    float3 shadowN   = isFirstPerson ? normalize(lerp(geomN, L, 0.65)) : geomN;

    float geomShadow = (sunSkyGate > 0.001)
        ? sampleAvatarCascadedShadow(shadowPos, shadowN, L, inp.clipPos.xy, shadowTier)
        : 0.0;
    float cloudShadow = (sunSkyGate > 0.001 && cloudTier >= 0.5)
        ? sampleRealCloudShadowTiered(
            shadowPos,
            L,
            t,
            uFrame.cloudParams.x,
            uFrame.cloudParams.y,
            uFrame.cloudParams.z,
            cloudTier
        )
        : 1.0;
    float sunVis = geomShadow * cloudShadow;
    float shadow = sunVis * sunSkyGate;

    // Luminous Cool Sky-Blue Hemisphere Ambient + Warm Sunlit Ground-Bounce (matching `voxel.slang`!)
    // Keeps the Explorer's shaded face, hair, clothing & shaded sides of held blocks soft & airy!
    float hemi = N.y * 0.5 + 0.5;
    float3 skyDomeDay   = float3(0.34, 0.50, 0.72);
    float3 skyDomeNight = float3(0.022, 0.036, 0.072);
    float3 skyAmb = lerp(skyDomeNight, skyDomeDay, daylight) * lerp(0.76, 1.0, cloudShadow) * skyAmbGate;

    float antiSolar = saturate(dot(N, -L) * 0.25 + 0.75);
    float3 bounceDay = float3(0.24, 0.21, 0.16)
                     * lerp(float3(1.0, 1.0, 1.0), sunColor, 0.55)
                     * lerp(0.65, 1.0, cloudShadow)
                     * antiSolar;
    float3 groundBounce = lerp(float3(0.012, 0.018, 0.034), bounceDay, daylight) * skyAmbGate;

    float3 caveMin = float3(0.0018, 0.0020, 0.0028);
    float3 ambient = (caveMin + lerp(groundBounce, skyAmb, hemi)) * lerp(0.66, 1.0, microAo);

    // Direct Cook-Torrance GGX PBR lighting:
    // - Soft half-Lambert diffuse on skin/cloth (`-1.5 <= texLayer < -0.5`) keeps 5-finger phalanges
    //   & 3D facial features sculpted and readable without harsh creases, preserving GGX specular!
    float3 direct;
    if (isCutout) {
        direct = albedo * sunRad * (0.54 + 0.46 * abs(dot(N, L))) * shadow;
    } else if (isFoliage) {
        float ndotlWrap = saturate((dot(N, L) + 0.44) / 1.44);
        direct = albedo * sunRad * ndotlWrap * shadow;
    } else if (isSkinMesh) {
        float halfLambert = saturate((dot(N, L) + 0.30) / 1.30);
        float3 pbrDirect = evalDirectPBR(N, V, L, albedo, roughness, metallic, sunRad * shadow);
        float3 rawDiffuse = albedo * (1.0 - metallic) * sunRad * max(dot(N, L), 0.0) * shadow;
        float3 pbrSpecOnly = max(pbrDirect - rawDiffuse, float3(0.0, 0.0, 0.0));
        direct = albedo * (1.0 - metallic) * sunRad * halfLambert * shadow + pbrSpecOnly;
    } else {
        direct = evalDirectPBR(N, V, L, albedo, roughness, metallic, sunRad * shadow);
    }

    // Subtle cool moonlight fill outdoors at night (strictly zero inside caves!)
    if (night > 0.01 && playerSky > 0.01) {
        float3 moonDir = normalize(-L);
        float moonNdotL = max(dot(N, moonDir), 0.0);
        direct += albedo * float3(0.13, 0.20, 0.36) * moonNdotL * night * skyAmbGate;
    }

    // Physical F0-tinted sky reflection suppressed cleanly on rough matte cloth/skin/stone!
    float3 reflDir = reflect(-V, N);
    float ndotv = saturate(dot(N, V));
    float fresnelSpec = pow(1.0 - ndotv, 5.0);
    float3 F0 = lerp(float3(0.04, 0.04, 0.04), albedo, metallic);
    float3 envFresnel = F0 + (max(float3(1.0 - roughness, 1.0 - roughness, 1.0 - roughness), F0) - F0) * fresnelSpec;
    float matteDamp = 1.0 - smoothstep(0.58, 0.86, roughness);
    float smoothGate = max(metallic, matteDamp * matteDamp);
    float3 envRefl = evalPhysicalSkyHDR(reflDir, L)
                   * envFresnel
                   * smoothGate
                   * skyAmbGate
                   * (1.0 - roughness * 0.65)
                   * lerp(0.55, 1.0, cloudShadow)
                   * 0.38;

    // Gentle sunlit Fresnel silhouette separation on Explorer body (zero on caves!)
    float rimPow = pow(1.0 - ndotv, 3.8);
    float sunRimAlign = saturate(dot(N, L) * 0.50 + 0.50);
    float rimVis = rimPow * sunRimAlign * (0.04 + 0.14 * shadow) * daylight * sunSkyGate;
    float3 rimLight = sunRad * lerp(sunColor, albedo + float3(0.14, 0.14, 0.14), 0.35) * rimVis * 0.12;

    // Subtle directional camera-facing form fill on skin/suit so 5-finger phalanges & 3D ears read
    // cleanly outdoors (strictly gated by `skyAmbGate` -> 0.0 inside sealed pitch-black caves!)
    float3 camFill = float3(0.0, 0.0, 0.0);
    if (isSkinMesh) {
        float3 fillTint = lerp(float3(0.06, 0.07, 0.09), sunColor * 0.14, shadow);
        camFill = albedo * (1.0 - metallic * 0.65) * fillTint * ndotv * skyAmbGate * 0.55;
    }

    float3 color = albedo * (1.0 - metallic * 0.72) * ambient + direct + envRefl + rimLight + camFill;

    // Gentle sunlit underwater caustics on Explorer & held objects while submerged under open sky!
    if (shaderTier >= 0.5 && underwater > 0.01 && daylight > 0.02 && sunSkyGate > 0.01) {
        float caust = evalUnderwaterCaustics(inp.worldPos, L, t);
        float caustVis = lerp(0.30, 1.0, sunVis) * skyAmbGate;
        color += albedo * float3(0.30, 0.90, 1.00) * sunColor * caust * saturate(N.y * 0.6 + 0.4) * caustVis * daylight * underwater * 0.82;
    }

    // Dynamic warm candle-amber point lights matching `voxel.slang` (active even in pitch-dark caves!)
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
        float atten = pow(saturate(1.0 - normDist * normDist), 2.0) / (1.0 + 0.56 * distSq + 0.18 * dist);
        float flicker = 0.975 + 0.025 * sin(t * 5.2 + lPos.x * 1.9 + lPos.z * 2.7);
        float ndotlL = dot(N, lDir);
        float wrap = (ndotlL > -0.06)
            ? saturate((ndotlL + 0.28) / 1.28) * smoothstep(-0.06, 0.18, ndotlL)
            : 0.0;
        float3 candleTint = lerp(uFrame.lights[i].colorIntensity.rgb, float3(1.00, 0.72, 0.42), 0.65);
        float3 lRad = candleTint * (uFrame.lights[i].colorIntensity.w * 0.56) * flicker * atten;
        float3 pbrL = evalDirectPBR(N, V, lDir, albedo, roughness, metallic, lRad * 0.48);
        color += pbrL + albedo * (1.0 - metallic * 0.68) * lRad * wrap * 0.42;
    }

    // Crisp Jewel-Like Warm Candle-Amber Emissive Core matching `voxel.slang` 1:1!
    if (emissive > 0.02) {
        float pulse = 0.96 + 0.04 * sin(t * 4.0 + inp.worldPos.x * 1.3);
        if (isVoxelBlock) {
            color += albedo * float3(3.4, 2.35, 1.15) * emissive * pulse;
        } else {
            color += albedo * emissive * 2.55 * pulse;
        }
    }

    color = applyInsideCloudFogTiered(color, uFrame.cameraPos.xyz, -V, camDist, L, t, cloudTier);
    color = applyUnderwaterFog(color, -V, camDist, L, t, underwater);

    return float4(color, 1.0);
}
