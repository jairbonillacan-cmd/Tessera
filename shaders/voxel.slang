// Devand Engine - Full HDR PBR Voxel, Sculpted Tree & Flora Shader
// Features:
// - 3-Channel PBR Texture2DArray (Albedo + Tangent-Space Normal Map + Roughness/Metallic/AO/Emissive)
// - 16x Hardware Anisotropic Filtering + Linear Mipmaps + 4x MSAA
// - True Cook-Torrance GGX Specular + 2-Cascade 16-Tap Poisson Soft Shadows + Real 3D Cloud Shadows
// - Propagated 3D Skylight Visibility (dramatic dark stone interiors lit warmly by Amber Lanterns!)
// - Foliage Subsurface Scattering (backlit golden leaves) + Stacked Sine-Wave Breeze
// - 16-Step Volumetric Sun Shafts (God Rays) & Pure Linear HDR Output for Dual-Kawase Bloom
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

static const float AO_CURVE[4] = { 0.28, 0.55, 0.80, 1.00 };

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

float sampleBlendedCascadedShadow(float3 worldPos, float3 geomNormal, float3 sunDir, float camDist, float2 screenPos, bool isCutout) {
    float ndotl = dot(geomNormal, sunDir);
    if (!isCutout && ndotl <= 0.0) {
        return 0.0;
    }
    float biasMul = isCutout ? 0.022 : (0.040 + 0.035 * (1.0 - saturate(ndotl)));
    float3 biasedNear = worldPos + geomNormal * biasMul;
    float3 biasedFar  = worldPos + geomNormal * (biasMul * 2.2);

    float split = uFrame.cloudParams.w;
    float blendStart = split * 0.76;

    if (camDist < blendStart) {
        return sampleCascadePoisson(uShadowNear, uFrame.lightViewProjNear, biasedNear, screenPos, 2.35, 0.00075);
    } else if (camDist < split) {
        float sNear = sampleCascadePoisson(uShadowNear, uFrame.lightViewProjNear, biasedNear, screenPos, 2.35, 0.00075);
        float sFar  = sampleCascadePoisson(uShadowFar,  uFrame.lightViewProjFar,  biasedFar,  screenPos, 2.65, 0.00135);
        float t = smoothstep(blendStart, split, camDist);
        return lerp(sNear, sFar, t);
    } else {
        return sampleCascadePoisson(uShadowFar, uFrame.lightViewProjFar, biasedFar, screenPos, 2.65, 0.00135);
    }
}

// 12-Step Volumetric Sun Shafts (God Rays) slicing dramatically through birch trunks & oak canopies!
float3 evalGodRaysHDR(float3 camPos, float3 worldPos, float3 sunDir, float2 screenPos, float strength) {
    if (strength <= 0.01 || sunDir.y <= 0.01) {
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

    const int STEPS = 12;
    float stepLen = marchDist / float(STEPS);
    float jitter = interleavedGradientNoise(screenPos);
    float accum = 0.0;

    for (int i = 0; i < STEPS; i++) {
        float d = (float(i) + jitter) * stepLen;
        float3 samplePos = camPos + rayDir * d;
        float vis = (d < uFrame.cloudParams.w * 0.92)
            ? sampleShadowFast(uShadowNear, uFrame.lightViewProjNear, samplePos)
            : sampleShadowFast(uShadowFar,  uFrame.lightViewProjFar,  samplePos);
        float cloudVis = sampleRealCloudShadow(
            samplePos,
            sunDir,
            uFrame.cameraPos.w,
            uFrame.cloudParams.x,
            uFrame.cloudParams.y,
            uFrame.cloudParams.z
        );
        float heightDensity = exp(-max(samplePos.y - 16.0, 0.0) * 0.048);
        accum += vis * cloudVis * heightDensity;
    }

    float density = (accum / float(STEPS)) * (marchDist / 58.0);
    float daylight = smoothstep(-0.08, 0.14, sunDir.y);
    float3 sunTrans = evalSunTransmittance(sunDir.y);
    float3 shaftTint = sunTrans * float3(1.88, 1.38, 0.64);
    return shaftTint * density * phase * strength * daylight * 0.56;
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

    float4 matSample = uMaterialArray.Sample(arrayUv);
    float roughness = clamp(matSample.r, 0.06, 1.0);
    float metallic  = matSample.g;
    float microAo   = matSample.b;
    float emissive  = matSample.a;

    // Tangent-Space Normal Mapping with smooth distance fade to preserve crispness
    float3 T, B, geomN;
    unpackVoxelTBN(inp.normalIdx, T, B, geomN);
    float3 toCam = uFrame.cameraPos.xyz - inp.worldPos;
    float camDist = length(toCam);
    float3 V = toCam / max(camDist, 0.0001);

    float3 N = geomN;
    if (!isCutout && camDist < 55.0) {
        float3 nTex = uNormalArray.Sample(arrayUv).xyz * 2.0 - 1.0;
        float normalStrength = (1.0 - smoothstep(26.0, 55.0, camDist)) * 0.72;
        nTex.xy *= normalStrength;
        N = normalize(T * nTex.x + B * nTex.y + geomN * max(nTex.z, 0.2));
    }

    float3 albedo = albedoSample.rgb;
    float3 L = normalize(uFrame.sunDir.xyz);
    float sunIntensity = uFrame.sunDir.w;

    // World-space multi-octave organic modulation (eliminates repetitive grass & stone wallpaper tiling!)
    if (inp.tileIdx == 0u || inp.tileIdx == 1u || inp.tileIdx == 2u || inp.tileIdx == 16u) {
        float macro = fbm2D(inp.worldPos.xz * 0.052);
        float micro = valueNoise2D(inp.worldPos.xz * 0.30);
        float3 mossTint = float3(0.76, 0.95, 0.72);
        float3 goldTint = float3(1.10, 0.94, 0.64);
        float3 coolTint = float3(0.66, 0.82, 0.74);
        albedo *= lerp(coolTint, lerp(mossTint, goldTint, macro), 0.38 + 0.62 * micro);
    } else if (inp.tileIdx == 3u || inp.tileIdx == 17u) {
        // Subtle ancient stonework weathering across walls & arches (breaks brick repetition!)
        float w1 = fbm2D(inp.worldPos.xy * 0.18 + inp.worldPos.zy * 0.18);
        float w2 = valueNoise2D(inp.worldPos.xz * 0.35 + inp.worldPos.y * 0.25);
        albedo *= lerp(0.76, 1.14, w1 * 0.7 + w2 * 0.3);
    } else if (isFoliage && !isCutout) {
        float leafVar = fbm2D(inp.worldPos.xz * 0.14 + inp.worldPos.y * 0.09);
        albedo *= lerp(0.80, 1.22, leafVar);
    }

    // Physically-transmitted directional sunlight + subtle moonlight at night
    float daylight = smoothstep(-0.10, 0.14, L.y);
    float night = smoothstep(0.06, -0.14, L.y);
    float3 sunTrans = evalSunTransmittance(L.y);
    float3 sunRadiance = sunTrans * float3(2.15, 1.88, 1.52) * sunIntensity * daylight;

    float geomShadow = sampleBlendedCascadedShadow(inp.worldPos, geomN, L, camDist, inp.clipPos.xy, isCutout);
    float cloudShadow = sampleRealCloudShadow(
        inp.worldPos,
        L,
        uFrame.cameraPos.w,
        uFrame.cloudParams.x,
        uFrame.cloudParams.y,
        uFrame.cloudParams.z
    );
    float shadow = geomShadow * cloudShadow;

    // Direct Cook-Torrance GGX PBR lighting
    float3 directLight = isCutout
        ? (albedo * sunRadiance * (0.48 + 0.52 * abs(dot(N, L))) * shadow)
        : evalDirectPBR(N, V, L, albedo, roughness, metallic, sunRadiance * shadow);

    // Subtle cool moonlight on exposed terrain at night
    if (night > 0.01) {
        float3 moonDir = normalize(-L);
        float moonNdotL = max(dot(N, moonDir), 0.0);
        directLight += albedo * float3(0.14, 0.22, 0.40) * moonNdotL * night * (inp.skyVis * inp.skyVis);
    }

    // Foliage Subsurface Scattering (luminous sunlit leaf translucency like Image 2!)
    float3 sssContrib = float3(0.0, 0.0, 0.0);
    if (isFoliage) {
        float backlit = pow(saturate(dot(V, -L)), 2.6);
        float wrap = saturate((dot(geomN, L) + 0.65) / 1.65);
        float sssShadow = lerp(0.24, 1.0, shadow);
        sssContrib = albedo * sunRadiance * (backlit * 0.85 + wrap * 0.24) * sssShadow;
    }

    // True 3D Propagated Sky Light Hemisphere Ambient + Bounce GI
    // Deep inside caves/stone sanctuary: skyVis -> 0.0 (velvety dark stone lit warmly by Amber Lantern!)
    float skyFactor = pow(clamp(inp.skyVis, 0.0, 1.0), 1.85);
    float hemi = N.y * 0.5 + 0.5;
    float3 skyTopCol = evalPhysicalSkyHDR(float3(0.0, 0.85, 0.1), L);
    float3 skySideCol = evalPhysicalSkyHDR(normalize(float3(N.x, 0.22, N.z)), L);
    float3 skyFill = lerp(skySideCol, skyTopCol, hemi) * (0.24 + 0.14 * daylight) * skyFactor;
    float3 groundBounce = float3(0.11, 0.088, 0.058) * (0.30 + 0.70 * daylight) * lerp(0.04, 1.0, skyFactor);
    float3 caveFloor = float3(0.004, 0.0055, 0.009);

    float faceShade = isCutout ? 0.96 : ((abs(geomN.x) > 0.5) ? 0.88 : ((abs(geomN.z) > 0.5) ? 0.94 : ((geomN.y < -0.5) ? 0.70 : 1.0)));
    float combinedAo = lerp(1.0, inp.ao, uFrame.params.y) * lerp(0.62, 1.0, microAo);

    float3 ambient = (caveFloor + lerp(groundBounce, skyFill, hemi)) * faceShade * combinedAo;
    float3 reflDir = reflect(-V, N);
    float3 envRefl = evalPhysicalSkyHDR(reflDir, L) * skyFactor * (1.0 - roughness) * lerp(0.04, 0.85, metallic) * combinedAo;

    float3 color = albedo * (1.0 - metallic * 0.75) * ambient + directLight + sssContrib + envRefl;

    // Real-Time Dynamic Warm Point Lights (dramatic warm golden pool fading into cool cave corners!)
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
        float atten = pow(saturate(1.0 - normDist * normDist), 2.1) / (1.0 + 0.36 * distSq);
        float flicker = 0.965 + 0.035 * sin(t * 5.6 + lPos.x * 1.9 + lPos.z * 2.7);
        float3 lRad = uFrame.lights[i].colorIntensity.rgb * uFrame.lights[i].colorIntensity.w * flicker * atten;

        float3 pbrL = evalDirectPBR(N, V, lDir, albedo, roughness, metallic, lRad);
        float wrapBounce = saturate((dot(geomN, lDir) + 0.45) / 1.45) * 0.20;
        color += (pbrL + albedo * lRad * wrapBounce) * lerp(0.45, 1.0, combinedAo);
    }

    // Blazing HDR Emissive Core (dark forged iron cage stays crisp while molten-amber glass blooms!)
    if (emissive > 0.02) {
        float pulse = 0.95 + 0.05 * sin(t * 4.2 + inp.worldPos.x * 1.3);
        color += albedo * float3(6.8, 3.6, 1.05) * emissive * pulse;
    }

    // 12-Step Volumetric Sun Shafts (God Rays) + Subtle Atmospheric Aerial Perspective Mist
    float3 shafts = evalGodRaysHDR(uFrame.cameraPos.xyz, inp.worldPos, L, inp.clipPos.xy, uFrame.params.z);
    color += shafts * lerp(0.18, 1.0, skyFactor);

    float fogStart = uFrame.skyZenith.w * 1.35;
    float fogEnd = uFrame.skyHorizon.w;
    float fogT = smoothstep(fogStart, fogEnd, camDist);
    float forestMist = (1.0 - exp(-camDist * 0.0036)) * 0.16 * daylight * skyFactor;
    float totalFog = clamp(max(fogT * 0.92, forestMist), 0.0, 0.92);

    float3 fogColor = evalPhysicalSkyHDR(-V, L);
    color = lerp(color, fogColor, totalFog);

    // Volumetric cloud mist wraps voxels smoothly whenever camera flies inside a cloud deck!
    color = applyInsideCloudFog(color, uFrame.cameraPos.xyz, -V, camDist, L, uFrame.cameraPos.w);

    return float4(color, 1.0);
}
