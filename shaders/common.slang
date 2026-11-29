// Devand Engine - Shared Slang HDR Math:
// - Physically-Based Rayleigh + Mie + Ozone Atmospheric Scattering
// - Cook-Torrance GGX Microfacet PBR & Tangent-Space Voxel TBN
// - 2-Cascade 16-Tap Rotated Weighted Poisson Soft Shadows + Synchronized 3-Layer 3D Cloud Shadows
// - Volumetric Inside-Cloud Immersion + True Underwater Beer-Lambert Absorption, Fog & Caustics

static const uint MAX_POINT_LIGHTS = 64;
static const float PI = 3.14159265359;

struct PointLight {
    float4 posRadius;      // xyz = world position, w = radius
    float4 colorIntensity; // rgb = linear HDR color, w = intensity
};

struct FrameUniforms {
    float4x4 viewProj;
    float4x4 invViewProj;
    float4x4 lightViewProjNear; // Cascade 0: razor-crisp 24m radius (~2.34cm/texel!)
    float4x4 lightViewProjFar;  // Cascade 1: wide 148m woodland coverage
    float4 cameraPos;           // xyz = eye world pos, w = elapsed time (s) [freezes on pause!]
    float4 sunDir;              // xyz = normalized direction TO sun, w = sun intensity
    float4 skyZenith;           // rgb = zenith tint, w = fog start distance
    float4 skyHorizon;          // rgb = horizon tint, w = fog end distance
    float4 params;              // x = point light count, y = AO strength, z = god rays strength, w = exposure
    float4 cloudParams;         // x = base cloud altitude (112.0), y = wind speed (1.45), z = cloud shadow strength, w = near cascade split
    float4 postParams;          // x = bloom strength, y = 1.0 / SHADOW_MAP_SIZE, z = time of day factor, w = underwaterFactor (0..1)
    float4 qualityParams;       // x = shaderTier (0..2), y = shadowTier (0..4), z = cloudTier (0..3), w = playerSkyLight (0..1)
    float4 miningBoxMin;        // xyz = targeted block AABB min, w = mining progress (0..1; 0 = inactive)
    float4 miningBoxMax;        // xyz = targeted block AABB max, w = hit strike pulse (0..1)
    PointLight lights[MAX_POINT_LIGHTS];
};

static const float2 POISSON_DISK[16] = {
    float2(-0.94201624, -0.39906216),
    float2( 0.94558609, -0.76890725),
    float2(-0.09418410, -0.92938870),
    float2( 0.34495938,  0.29387760),
    float2(-0.91588581,  0.45771432),
    float2(-0.81544232, -0.87912464),
    float2(-0.38277543,  0.27676845),
    float2( 0.97484398,  0.75648379),
    float2( 0.44323325, -0.97511554),
    float2( 0.53742981, -0.47373420),
    float2(-0.26496911, -0.41893023),
    float2( 0.79197514,  0.19090188),
    float2(-0.24188840,  0.99706507),
    float2(-0.81409955,  0.91437590),
    float2( 0.19984126,  0.78641367),
    float2( 0.14383161, -0.14100790)
};

float3 unpackVoxelNormal(uint faceIdx) {
    switch (faceIdx & 7u) {
        case 0u: return float3( 1.0,  0.0,  0.0);
        case 1u: return float3(-1.0,  0.0,  0.0);
        case 2u: return float3( 0.0,  1.0,  0.0);
        case 3u: return float3( 0.0, -1.0,  0.0);
        case 4u: return float3( 0.0,  0.0,  1.0);
        default: return float3( 0.0,  0.0, -1.0);
    }
}

void unpackVoxelTBN(uint faceIdx, out float3 T, out float3 B, out float3 N) {
    switch (faceIdx & 7u) {
        case 0u: N = float3( 1, 0, 0); T = float3( 0, 0, 1); B = float3(0,-1, 0); break;
        case 1u: N = float3(-1, 0, 0); T = float3( 0, 0, 1); B = float3(0,-1, 0); break;
        case 2u: N = float3( 0, 1, 0); T = float3( 1, 0, 0); B = float3(0, 0, 1); break;
        case 3u: N = float3( 0,-1, 0); T = float3( 1, 0, 0); B = float3(0, 0, 1); break;
        case 4u: N = float3( 0, 0, 1); T = float3( 1, 0, 0); B = float3(0,-1, 0); break;
        default: N = float3( 0, 0,-1); T = float3(-1, 0, 0); B = float3(0,-1, 0); break;
    }
}

float interleavedGradientNoise(float2 pixelCoord) {
    return frac(52.9829189 * frac(dot(pixelCoord, float2(0.06711056, 0.00583715))));
}

float hash21(float2 p) {
    p = frac(p * float2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return frac(p.x * p.y);
}

float valueNoise2D(float2 p) {
    float2 i = floor(p);
    float2 f = frac(p);
    f = f * f * (3.0 - 2.0 * f);
    float a = hash21(i);
    float b = hash21(i + float2(1.0, 0.0));
    float c = hash21(i + float2(0.0, 1.0));
    float d = hash21(i + float2(1.0, 1.0));
    return lerp(lerp(a, b, f.x), lerp(c, d, f.x), f.y);
}

float fbm2D(float2 p) {
    float v = 0.0;
    float a = 0.5;
    for (int i = 0; i < 3; i++) {
        v += valueNoise2D(p) * a;
        p = p * 2.03 + float2(13.7, 7.9);
        a *= 0.5;
    }
    return v;
}

// =========================================================================
// 3-Layer 5-Tier Altitude-Smart 3D Cloud Density, Shadows & Inside-Cloud Mist
// Synchronized 1:1 with `crates/devand_render/src/clouds.rs::CLOUD_LAYERS`!
// - Layer 0: y = 94..112.2 (Low Fair-Weather Cumulus, ~34% shadow, frames valley horizon!)
// - Layer 1: y = 212..246 (Mid Towering Cumulus, ~74% shadow)
// - Layer 2: y = 360..378 (High Stratospheric Altocumulus, ~24% shadow)
// =========================================================================
float evalCloudLayerDensity2D(float2 cloudXZ, float freq, float2 seedOff, float lo, float hi) {
    float2 p = cloudXZ * freq + seedOff;
    float warpX = (valueNoise2D(p * 0.52 + float2(3.1, 7.4)) - 0.5) * 0.62;
    float warpZ = (valueNoise2D(p * 0.52 + float2(17.2, -5.8)) - 0.5) * 0.62;
    float2 q = p + float2(warpX, warpZ);

    float o1 = valueNoise2D(q);
    float o2 = valueNoise2D(q * 1.85 + float2(19.3, 41.7));
    float o3 = valueNoise2D(q * 3.10 + float2(53.7, 11.9));
    float b2 = min(abs(o2 * 2.0 - 1.0) * 1.35, 1.0);
    float b3 = min(abs(o3 * 2.0 - 1.0) * 1.35, 1.0);
    float d = o1 * 0.62 + (o2 * 0.68 + b2 * 0.32) * 0.27 + (o3 * 0.65 + b3 * 0.35) * 0.11;
    return smoothstep(lo, hi, d);
}

float evalCloudLayerShadow(
    float3 worldPos,
    float3 sunDir,
    float time,
    float alt,
    float freq,
    float2 seedOff,
    float2 drift,
    float lo,
    float hi,
    float spread,
    float shadowOpacity,
    bool softFilter
) {
    // Only cloud decks strictly ABOVE `worldPos.y` cast shadows onto `worldPos`!
    if (worldPos.y >= alt + 1.0) {
        return 1.0;
    }
    float t = (alt - worldPos.y) / max(sunDir.y, 0.14);
    float2 hitXZ = worldPos.xz + sunDir.xz * t - drift * time;

    float c = evalCloudLayerDensity2D(hitXZ, freq, seedOff, lo, hi);
    if (softFilter) {
        c = c * 0.50
          + evalCloudLayerDensity2D(hitXZ + float2( spread,  0.5 * spread), freq, seedOff, lo, hi) * 0.25
          + evalCloudLayerDensity2D(hitXZ + float2(-spread, -0.5 * spread), freq, seedOff, lo, hi) * 0.25;
    }
    return 1.0 - c * shadowOpacity;
}

float sampleRealCloudShadowTiered(
    float3 worldPos,
    float3 sunDir,
    float time,
    float cloudAlt,
    float driftSpeed,
    float strength,
    float cloudTier
) {
    if (cloudTier < 0.5 || sunDir.y <= 0.03 || strength <= 0.001) {
        return 1.0;
    }
    bool softBase = (cloudTier >= 2.5);
    // Layer 0 (y = 94..112.2): Low Fair-Weather Cumulus -> soft ~34% shadow
    float s0 = evalCloudLayerShadow(
        worldPos, sunDir, time,
        94.0, 0.0135, float2(0.0, 0.0), float2(1.45, 0.44), 0.48, 0.69, 6.0, 0.34, softBase
    );
    // Layer 1 (y = 212..246): Mid Towering Cumulus -> dramatic ~74% shadow
    float s1 = (cloudTier >= 1.5)
        ? evalCloudLayerShadow(
            worldPos, sunDir, time,
            212.0, 0.0080, float2(73.1, 117.4), float2(2.25, 0.72), 0.50, 0.68, 10.5, 0.74, false
        )
        : 1.0;
    // Layer 2 (y = 360..378): High Stratospheric Altocumulus -> delicate ~24% shadow
    float s2 = (cloudTier >= 2.5)
        ? evalCloudLayerShadow(
            worldPos, sunDir, time,
            360.0, 0.0052, float2(191.7, 43.2), float2(3.60, 1.12), 0.52, 0.71, 15.0, 0.24, false
        )
        : 1.0;
    float combined = clamp(s0 * s1 * s2, 0.14, 1.0);
    return lerp(1.0, combined, strength);
}

float sampleRealCloudShadow(float3 worldPos, float3 sunDir, float time, float cloudAlt, float driftSpeed, float strength) {
    return sampleRealCloudShadowTiered(worldPos, sunDir, time, cloudAlt, driftSpeed, strength, 3.0);
}

// Evaluates continuous 3D cloud vapor density (0..1) across active cloud decks!
float evalCloudDensity3DTiered(float3 worldPos, float time, float cloudTier) {
    if (cloudTier < 0.5) {
        return 0.0;
    }
    float density = 0.0;

    // Layer 0: y = 94..112.2 (Low Fair-Weather Cumulus, 5 sculpted tiers)
    if (worldPos.y >= 92.5 && worldPos.y <= 114.2) {
        float2 xz = worldPos.xz - float2(1.45, 0.44) * time;
        float d2 = evalCloudLayerDensity2D(xz, 0.0135, float2(0.0, 0.0), 0.48, 0.69);
        if (d2 > 0.05) {
            float topH = lerp(3.4, 18.2, d2);
            float yRel = worldPos.y - 94.0;
            float vMask = smoothstep(-1.2, 1.5, yRel) * (1.0 - smoothstep(topH - 2.0, topH + 1.4, yRel));
            density = max(density, d2 * vMask * 0.85);
        }
    }

    // Layer 1: y = 212..246 (Mid Towering Cumulus, 5 sculpted tiers)
    if (cloudTier >= 1.5 && worldPos.y >= 210.0 && worldPos.y <= 248.5) {
        float2 xz = worldPos.xz - float2(2.25, 0.72) * time;
        float d2 = evalCloudLayerDensity2D(xz, 0.0080, float2(73.1, 117.4), 0.50, 0.68);
        if (d2 > 0.05) {
            float topH = lerp(6.5, 34.0, d2);
            float yRel = worldPos.y - 212.0;
            float vMask = smoothstep(-1.8, 2.5, yRel) * (1.0 - smoothstep(topH - 3.2, topH + 2.0, yRel));
            density = max(density, d2 * vMask * 1.00);
        }
    }

    // Layer 2: y = 360..378 (High Stratospheric Altocumulus, 5 sculpted tiers)
    if (cloudTier >= 2.5 && worldPos.y >= 358.5 && worldPos.y <= 380.0) {
        float2 xz = worldPos.xz - float2(3.60, 1.12) * time;
        float d2 = evalCloudLayerDensity2D(xz, 0.0052, float2(191.7, 43.2), 0.52, 0.71);
        if (d2 > 0.05) {
            float topH = lerp(3.6, 18.0, d2);
            float yRel = worldPos.y - 360.0;
            float vMask = smoothstep(-1.4, 2.0, yRel) * (1.0 - smoothstep(topH - 2.4, topH + 1.6, yRel));
            density = max(density, d2 * vMask * 0.78);
        }
    }

    if (density > 0.005) {
        float wisp = fbm2D(worldPos.xz * 0.085 + float2(time * 0.35, -time * 0.22) + worldPos.y * 0.06);
        density = saturate(density * (0.72 + 0.56 * wisp));
    }
    return density;
}

float evalCloudDensity3D(float3 worldPos, float time) {
    return evalCloudDensity3DTiered(worldPos, time, 3.0);
}

// =========================================================================
// Physically-Based Rayleigh + Mie + Ozone Atmospheric Scattering (Linear HDR!)
// Tuned for calm, crisp natural Nordic/woodland daylight (neutral warm-white
// sun above ~15 deg, reserving deep golden-amber strictly for true sunrise/sunset!)
// =========================================================================
float3 evalSunTransmittance(float sunY) {
    float elev = max(sunY, -0.05);
    float airMass = 1.0 / (max(elev, 0.025) + 0.15 * pow(max(elev * 57.2958 + 3.8, 0.1), -1.253));
    float3 betaR = float3(0.050, 0.115, 0.275);
    float3 betaO = float3(0.024, 0.028, 0.004);
    float3 betaM = float3(0.030, 0.030, 0.030);
    return exp(-(betaR + betaO * 0.55 + betaM) * airMass * 0.44);
}

// Natural daylight white-balance:
// - Normal daytime (sunY > 0.22, ~13°+): clean, bright natural warm-white (1.00, 0.96, 0.89)
// - True golden hour / sunset (sunY < 0.20): smooth transition into authentic golden-amber
float3 evalNaturalSunColor(float sunY) {
    float3 dayNeutral = float3(1.00, 0.96, 0.89);
    float3 sunsetGold = float3(1.08, 0.72, 0.38);
    float3 duskEmber  = float3(1.02, 0.44, 0.20);
    float sunsetBlend = 1.0 - smoothstep(0.05, 0.21, sunY);
    float duskBlend   = 1.0 - smoothstep(-0.02, 0.09, sunY);
    return lerp(lerp(dayNeutral, sunsetGold, sunsetBlend), duskEmber, duskBlend * 0.65);
}

float3 evalPhysicalSkyHDR(float3 dir, float3 sunDir) {
    float3 d = normalize(dir);
    float up = max(d.y, 0.0);
    float sunDot = dot(d, sunDir);
    float daylight   = smoothstep(-0.12, 0.12, sunDir.y);
    // Strictly reserve sunset/twilight warm wash for true low sun (< 11 deg)!
    float twilight   = smoothstep(-0.14, 0.02, sunDir.y) * (1.0 - smoothstep(0.05, 0.16, sunDir.y));
    float goldenHour = smoothstep(-0.02, 0.06, sunDir.y) * (1.0 - smoothstep(0.10, 0.20, sunDir.y));

    float viewOptical = 1.0 / (up + 0.18);
    float horizonPow = pow(1.0 - up, 4.2);

    float3 sunColor = evalNaturalSunColor(sunDir.y);
    float highSun = clamp(sunDir.y * 1.5, 0.0, 1.0);
    // Rich AAA cerulean azure zenith grading cleanly to luminous sky-blue above the rolling hills!
    // Tighter `horBand = pow(1.0 - up, 5.4)` keeps lower sky unmistakably cerulean (zero grey bleach!).
    float3 zenithDay  = float3(0.048, 0.215, 0.790) * (0.84 + 0.16 * highSun);
    float3 midSkyDay  = float3(0.155, 0.440, 0.900) * (0.86 + 0.14 * highSun);
    float3 horizonDay = lerp(float3(0.47, 0.72, 0.96), float3(0.98, 0.56, 0.26), twilight * 0.70 + goldenHour * 0.28);

    float3 zenithNight  = float3(0.005, 0.013, 0.044);
    float3 midSkyNight  = float3(0.010, 0.022, 0.064);
    float3 horizonNight = float3(0.016, 0.032, 0.086);

    float3 zenith  = lerp(zenithNight, zenithDay, daylight);
    float3 midSky  = lerp(midSkyNight, midSkyDay, daylight);
    float3 horizon = lerp(horizonNight, horizonDay, daylight);
    float midBand = pow(1.0 - up, 1.65);
    float horBand = pow(1.0 - up, 5.40);
    float3 rayleigh = lerp(lerp(zenith, midSky, midBand), horizon, horBand);

    // Subtle horizon glow ONLY during genuine sunrise/sunset (zero midday pink/peach wash!)
    float sunAzimGlow = pow(max(sunDot, 0.0), 4.0) * horizonPow;
    rayleigh += float3(1.08, 0.68, 0.30) * (goldenHour * 0.58 + twilight * 0.54) * sunAzimGlow;
    rayleigh += float3(0.86, 0.42, 0.20) * twilight * 0.18 * horizonPow;

    // Dual-scale Rayleigh/Mie solar aureole (crisp forward scatter + gentle optical glow!)
    float g = 0.84;
    float g2 = g * g;
    float miePhase = (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * sunDot, 0.026), 1.5));
    float aureoleWide = pow(max(sunDot, 0.0), 8.0) * 0.11 + pow(max(sunDot, 0.0), 32.0) * 0.14;
    float3 mieColor = lerp(float3(0.99, 0.99, 0.97), float3(1.20, 0.78, 0.38), max(goldenHour, twilight));
    float3 mie = mieColor * sunColor * (miePhase * 0.19 + aureoleWide) * daylight;

    float3 moonDir = normalize(-sunDir);
    float night = smoothstep(0.06, -0.14, sunDir.y);
    float moonDot = max(dot(d, moonDir), 0.0);
    float3 moonGlow = float3(0.18, 0.30, 0.52) * (pow(moonDot, 14.0) * 0.22 + pow(moonDot, 180.0) * 1.15) * night;

    float3 sky = rayleigh * (0.91 + 0.09 * min(viewOptical * 0.24, 1.35)) + mie + moonGlow;

    if (d.y < 0.0) {
        float down = clamp(-d.y * 2.4, 0.0, 1.0);
        float3 groundHazeDay = lerp(float3(0.42, 0.58, 0.74), float3(0.50, 0.40, 0.32), twilight * 0.50);
        float3 groundHazeNight = float3(0.010, 0.015, 0.032);
        float3 groundHaze = lerp(groundHazeNight, groundHazeDay, daylight);
        sky = lerp(horizon * 0.95, groundHaze, pow(down, 0.68));
    }
    return max(sky, float3(0.0, 0.0, 0.0));
}

// Clean pale sky-blue aerial perspective haze for distant woodland hills (warm glow only at sunset!)
float3 evalAerialHazeHDR(float3 viewDir, float3 sunDir) {
    float3 d = normalize(viewDir);
    float3 skyCol = evalPhysicalSkyHDR(d, sunDir);
    float daylight = smoothstep(-0.10, 0.14, sunDir.y);
    float sunsetWarm = 1.0 - smoothstep(0.05, 0.20, sunDir.y);
    float3 sunColor = evalNaturalSunColor(sunDir.y);
    float sunInscatter = pow(saturate(dot(d, sunDir)), 4.0) * (1.0 - saturate(abs(d.y) * 1.9));
    float3 scatterTint = lerp(float3(0.86, 0.94, 1.02), float3(1.18, 0.76, 0.42), sunsetWarm) * sunColor;
    return skyCol + scatterTint * sunInscatter * lerp(0.08, 0.22, sunsetWarm) * daylight;
}

// =========================================================================
// Cook-Torrance GGX Microfacet PBR
// =========================================================================
float3 evalDirectPBR(float3 N, float3 V, float3 L, float3 albedo, float roughness, float metallic, float3 radiance) {
    float ndotl = max(dot(N, L), 0.0);
    if (ndotl <= 0.0) {
        return float3(0.0, 0.0, 0.0);
    }
    float ndotv = max(dot(N, V), 0.001);
    float3 H = normalize(V + L);
    float ndoth = max(dot(N, H), 0.0);
    float hdotv = max(dot(H, V), 0.0);

    float r = clamp(roughness, 0.06, 1.0);
    float a = r * r;
    float a2 = a * a;

    float denom = (ndoth * ndoth) * (a2 - 1.0) + 1.0;
    float D = a2 / max(PI * denom * denom, 0.0001);

    float k = (r + 1.0);
    k = (k * k) * 0.125;
    float gv = ndotv / (ndotv * (1.0 - k) + k);
    float gl = ndotl / (ndotl * (1.0 - k) + k);
    float G = gv * gl;

    float3 F0 = lerp(float3(0.04, 0.04, 0.04), albedo, metallic);
    float3 F = F0 + (1.0 - F0) * pow(1.0 - hdotv, 5.0);

    float3 spec = (D * G * F) / max(4.0 * ndotv * ndotl, 0.001);
    float3 kD = (1.0 - F) * (1.0 - metallic);
    float3 diffuse = kD * albedo / PI;

    return (diffuse * PI + spec) * radiance * ndotl;
}

// =========================================================================
// Quality-Tiered Rotated Soft Shadow Maps (4-Tap PCF / 8-Tap / 16-Tap Poisson)
// Inner core taps carry slightly higher weight for razor-crisp sculpted block
// contact shadows while outer taps produce a silky natural penumbra!
// =========================================================================
float sampleCascadePCF4(
    Sampler2D shadowMap,
    float4x4 lightVP,
    float3 biasedPos,
    float2 screenPos,
    float spreadTexels,
    float depthBias,
    float invShadowRes
) {
    float4 lightClip = mul(lightVP, float4(biasedPos, 1.0));
    float3 ndc = lightClip.xyz / lightClip.w;
    float2 uv = ndc.xy * 0.5 + 0.5;
    if (uv.x < 0.004 || uv.x > 0.996 || uv.y < 0.004 || uv.y > 0.996 || ndc.z < 0.0 || ndc.z > 1.0) {
        return 1.0;
    }

    float currentDepth = ndc.z - depthBias;
    float angle = interleavedGradientNoise(screenPos) * 6.2831853;
    float s = sin(angle);
    float c = cos(angle);
    float2x2 rot = float2x2(c, -s, s, c);
    float2 radius = float2(spreadTexels * invShadowRes, spreadTexels * invShadowRes);

    static const float2 TAPS4[4] = {
        float2(-0.68, -0.68), float2( 0.68, -0.68),
        float2(-0.68,  0.68), float2( 0.68,  0.68)
    };
    float lit = 0.0;
    [unroll]
    for (int i = 0; i < 4; i++) {
        float2 offset = mul(rot, TAPS4[i]) * radius;
        float mapDepth = shadowMap.SampleLevel(uv + offset, 0.0).r;
        lit += (currentDepth <= mapDepth) ? 0.25 : 0.0;
    }
    return lit;
}

float sampleCascadePoisson8(
    Sampler2D shadowMap,
    float4x4 lightVP,
    float3 biasedPos,
    float2 screenPos,
    float spreadTexels,
    float depthBias,
    float invShadowRes
) {
    float4 lightClip = mul(lightVP, float4(biasedPos, 1.0));
    float3 ndc = lightClip.xyz / lightClip.w;
    float2 uv = ndc.xy * 0.5 + 0.5;
    if (uv.x < 0.004 || uv.x > 0.996 || uv.y < 0.004 || uv.y > 0.996 || ndc.z < 0.0 || ndc.z > 1.0) {
        return 1.0;
    }

    float currentDepth = ndc.z - depthBias;
    float angle = interleavedGradientNoise(screenPos) * 6.2831853;
    float s = sin(angle);
    float c = cos(angle);
    float2x2 rot = float2x2(c, -s, s, c);
    float2 radius = float2(spreadTexels * invShadowRes, spreadTexels * invShadowRes);

    float lit = 0.0;
    float totalW = 0.0;
    [unroll]
    for (int i = 0; i < 8; i++) {
        float2 tap = POISSON_DISK[i * 2];
        float w = lerp(1.24, 0.78, saturate(length(tap)));
        float2 offset = mul(rot, tap) * radius;
        float mapDepth = shadowMap.SampleLevel(uv + offset, 0.0).r;
        lit += ((currentDepth <= mapDepth) ? 1.0 : 0.0) * w;
        totalW += w;
    }
    return lit / max(totalW, 0.001);
}

float sampleCascadePoisson(
    Sampler2D shadowMap,
    float4x4 lightVP,
    float3 biasedPos,
    float2 screenPos,
    float spreadTexels,
    float depthBias,
    float invShadowRes
) {
    float4 lightClip = mul(lightVP, float4(biasedPos, 1.0));
    float3 ndc = lightClip.xyz / lightClip.w;
    float2 uv = ndc.xy * 0.5 + 0.5;
    if (uv.x < 0.004 || uv.x > 0.996 || uv.y < 0.004 || uv.y > 0.996 || ndc.z < 0.0 || ndc.z > 1.0) {
        return 1.0;
    }

    float currentDepth = ndc.z - depthBias;
    float angle = interleavedGradientNoise(screenPos) * 6.2831853;
    float s = sin(angle);
    float c = cos(angle);
    float2x2 rot = float2x2(c, -s, s, c);
    float2 radius = float2(spreadTexels * invShadowRes, spreadTexels * invShadowRes);

    float lit = 0.0;
    float totalW = 0.0;
    [unroll]
    for (int i = 0; i < 16; i++) {
        float2 tap = POISSON_DISK[i];
        float w = lerp(1.28, 0.76, saturate(length(tap)));
        float2 offset = mul(rot, tap) * radius;
        float mapDepth = shadowMap.SampleLevel(uv + offset, 0.0).r;
        lit += ((currentDepth <= mapDepth) ? 1.0 : 0.0) * w;
        totalW += w;
    }
    return lit / max(totalW, 0.001);
}

float sampleCascadeTiered(
    Sampler2D shadowMap,
    float4x4 lightVP,
    float3 biasedPos,
    float2 screenPos,
    float spreadTexels,
    float depthBias,
    float shadowTier,
    float invShadowRes
) {
    if (shadowTier < 0.5) {
        return 1.0;
    } else if (shadowTier < 1.5) {
        return sampleCascadePCF4(shadowMap, lightVP, biasedPos, screenPos, spreadTexels, depthBias, invShadowRes);
    } else if (shadowTier < 2.5) {
        return sampleCascadePoisson8(shadowMap, lightVP, biasedPos, screenPos, spreadTexels, depthBias, invShadowRes);
    } else {
        return sampleCascadePoisson(shadowMap, lightVP, biasedPos, screenPos, spreadTexels, depthBias, invShadowRes);
    }
}

float sampleShadowFast(Sampler2D shadowMap, float4x4 lightVP, float3 worldPos) {
    float4 lightClip = mul(lightVP, float4(worldPos, 1.0));
    float3 ndc = lightClip.xyz / lightClip.w;
    float2 uv = ndc.xy * 0.5 + 0.5;
    if (uv.x < 0.005 || uv.x > 0.995 || uv.y < 0.005 || uv.y > 0.995 || ndc.z < 0.0 || ndc.z > 1.0) {
        return 1.0;
    }
    float mapDepth = shadowMap.SampleLevel(uv, 0.0).r;
    return (ndc.z - 0.0014 <= mapDepth) ? 1.0 : 0.0;
}

// =========================================================================
// Animated Sunlit Underwater Caustics + Beer-Lambert Underwater Vision Fog
// All animation strictly reads `time` (`input.elapsed_secs`) -> freezes 100% on pause!
// =========================================================================
float evalUnderwaterCaustics(float3 worldPos, float3 sunDir, float time) {
    // Project caustic sheet obliquely along refracted sunlight direction
    float2 proj = worldPos.xz - sunDir.xz * (worldPos.y / max(sunDir.y, 0.35));

    // Dual-layer animated interference caustic web (sharp sunlit filaments + fine cross-ripple!)
    float2 p1 = proj * 1.38 + float2(time * 0.42, -time * 0.30);
    float2 p2 = float2(proj.x * 0.82 - proj.y * 0.57, proj.x * 0.57 + proj.y * 0.82) * 2.25
              + float2(-time * 0.38, time * 0.49) + float2(7.3, 19.1);
    float2 w1 = float2(sin(p1.y * 1.6 + time * 0.95), cos(p1.x * 1.5 - time * 0.82)) * 0.36;
    float2 w2 = float2(cos(p2.y * 1.8 - time * 1.05), sin(p2.x * 1.7 + time * 0.74)) * 0.34;
    float n1 = valueNoise2D(p1 + w1);
    float n2 = valueNoise2D(p2 + w2);

    // Ridge folding produces razor-crisp dancing caustic filaments & luminous node intersections!
    float r1 = 1.0 - abs(n1 * 2.0 - 1.0);
    float r2 = 1.0 - abs(n2 * 2.0 - 1.0);
    float primaryWeb = pow(saturate(r1 * r2 * 1.46), 3.1);
    float secondaryWeb = pow(saturate(max(r1, r2) * 0.65 + min(r1, r2) * 0.35), 4.6) * 0.48;
    return saturate(primaryWeb * 1.85 + secondaryWeb);
}

float3 applyUnderwaterFog(
    float3 sceneColor,
    float3 rayDir,
    float dist,
    float3 sunDir,
    float time,
    float underwaterFactor
) {
    if (underwaterFactor <= 0.001) {
        return sceneColor;
    }

    float daylight = smoothstep(-0.10, 0.16, sunDir.y);
    float upBias = saturate(rayDir.y * 0.55 + 0.45);
    float sunForward = pow(saturate(dot(rayDir, normalize(float3(sunDir.x, max(sunDir.y, 0.25), sunDir.z)))), 4.0);

    // Physical Beer-Lambert water absorption: red attenuates fastest, turquoise-blue penetrates deepest!
    float3 absorption = exp(-dist * float3(0.24, 0.072, 0.044));
    float3 absorbedScene = sceneColor * lerp(float3(0.76, 0.95, 1.04), absorption, 0.86);

    // Rich sunlit turquoise-cerulean underwater water-column scattering
    float3 deepDay = float3(0.010, 0.095, 0.165);
    float3 shallowDay = float3(0.045, 0.340, 0.440);
    float3 dayWaterFog = lerp(deepDay, shallowDay, pow(upBias, 1.35));
    dayWaterFog += float3(0.09, 0.46, 0.52) * sunForward * (0.35 + 0.65 * upBias);

    float3 nightWaterFog = lerp(float3(0.004, 0.018, 0.042), float3(0.012, 0.048, 0.088), upBias);
    float3 waterFog = lerp(nightWaterFog, dayWaterFog, daylight);

    // Subtle dancing crepuscular underwater light rays shimmering through the water column!
    float rayWave = valueNoise2D(float2(atan2(rayDir.z, rayDir.x) * 3.8 + time * 0.22, rayDir.y * 2.4 - time * 0.18));
    float rayBand = smoothstep(0.42, 0.86, rayWave) * smoothstep(-0.15, 0.65, rayDir.y) * daylight;
    float rayDist = 1.0 - exp(-dist * 0.11);
    waterFog += float3(0.07, 0.34, 0.38) * rayBand * (0.32 + 0.68 * sunForward) * rayDist;

    float fogT = saturate(1.0 - exp(-dist * 0.082));
    float3 underwaterCol = lerp(absorbedScene, waterFog, fogT);
    return lerp(sceneColor, underwaterCol, underwaterFactor);
}

// =========================================================================
// Volumetric Inside-Cloud Immersion
// Smoothly wraps the camera in sunlit swirling cloud vapor whenever inside any cloud deck!
// =========================================================================
float3 applyInsideCloudFogTiered(
    float3 sceneColor,
    float3 camPos,
    float3 rayDir,
    float distToSurface,
    float3 sunDir,
    float time,
    float cloudTier
) {
    if (cloudTier < 0.5) {
        return sceneColor;
    }
    float camD = evalCloudDensity3DTiered(camPos, time, cloudTier);
    if (camD <= 0.005) {
        return sceneColor;
    }

    float maxMarch = min(distToSurface, 28.0);
    float accum = camD * 0.35;
    static const float OFFSETS[4] = { 2.5, 7.0, 14.0, 23.0 };
    [unroll]
    for (int i = 0; i < 4; i++) {
        if (OFFSETS[i] < maxMarch) {
            float3 p = camPos + rayDir * OFFSETS[i];
            accum += evalCloudDensity3DTiered(p, time, cloudTier) * 0.28;
        }
    }

    float2 dirUvA = float2(atan2(rayDir.z, rayDir.x) * 1.45, rayDir.y * 3.2);
    float2 dirUvB = rayDir.xz * 2.8 + float2(rayDir.y * 2.4, -rayDir.y * 1.6);
    float bNear = fbm2D(dirUvA * 1.6 + float2(time * 0.16, -time * 0.09) + camPos.xz * 0.028);
    float bFar  = fbm2D(dirUvB * 2.2 - float2(time * 0.11,  time * 0.14) + camPos.xz * 0.015 + camPos.y * 0.04);
    float billow = saturate(bNear * 0.58 + bFar * 0.42);
    float puff = smoothstep(0.24, 0.82, billow);

    float fogFactor = 1.0 - exp(-accum * (maxMarch * 0.12 + 0.75) * (0.70 + 0.62 * puff));
    fogFactor = saturate(fogFactor * smoothstep(0.01, 0.24, camD));

    float daylight = smoothstep(-0.14, 0.14, sunDir.y);
    float twilight = 1.0 - smoothstep(0.05, 0.35, sunDir.y);
    float sunDot = saturate(dot(rayDir, sunDir));
    float forwardGlow = pow(sunDot, 4.5);
    float crownBias = saturate(rayDir.y * 0.5 + 0.5);
    float3 sunTrans = evalSunTransmittance(sunDir.y);

    float3 shadowVapor = float3(0.44, 0.54, 0.70);
    float3 brightVapor = float3(1.42, 1.48, 1.54);
    float3 dayMist = lerp(shadowVapor, brightVapor, saturate(0.22 + 0.52 * puff + 0.30 * crownBias));
    float3 sunBeam = lerp(float3(1.35, 1.24, 1.02), sunTrans * float3(1.85, 1.22, 0.72), twilight);
    dayMist += sunBeam * (0.08 + 0.72 * forwardGlow) * (0.45 + 0.55 * puff);

    float3 nightMist = lerp(float3(0.035, 0.055, 0.110), float3(0.095, 0.135, 0.235), puff * 0.7 + crownBias * 0.3);

    float3 cloudVapor = lerp(nightMist, dayMist, daylight);
    return lerp(sceneColor, cloudVapor, fogFactor * (0.80 + 0.16 * puff));
}

float3 applyInsideCloudFog(
    float3 sceneColor,
    float3 camPos,
    float3 rayDir,
    float distToSurface,
    float3 sunDir,
    float time
) {
    return applyInsideCloudFogTiered(sceneColor, camPos, rayDir, distToSurface, sunDir, time, 3.0);
}
