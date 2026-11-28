// Devand Engine - Shared Slang HDR Math:
// - Physically-Based Rayleigh + Mie + Ozone Atmospheric Scattering
// - Cook-Torrance GGX Microfacet PBR & Tangent-Space Voxel TBN
// - 2-Cascade 16-Tap Rotated Poisson Disk Soft Shadows + Real 3D Cloud Shadows
// - 16-Step Shadow-Mapped Volumetric Sun Shafts (God Rays)

static const uint MAX_POINT_LIGHTS = 64;
static const float PI = 3.14159265359;

struct PointLight {
    float4 posRadius;      // xyz = world position, w = radius
    float4 colorIntensity; // rgb = linear HDR color, w = intensity
};

struct FrameUniforms {
    float4x4 viewProj;
    float4x4 invViewProj;
    float4x4 lightViewProjNear; // Cascade 0: ultra-crisp 0..34m
    float4x4 lightViewProjFar;  // Cascade 1: wide 34..150m
    float4 cameraPos;           // xyz = eye world pos, w = elapsed time (s)
    float4 sunDir;              // xyz = normalized direction TO sun, w = sun intensity
    float4 skyZenith;           // rgb = zenith tint, w = fog start distance
    float4 skyHorizon;          // rgb = horizon tint, w = fog end distance
    float4 params;              // x = point light count, y = AO strength, z = god rays strength, w = exposure
    float4 cloudParams;         // x = cloud altitude (74.0), y = wind speed (1.6), z = cloud shadow strength, w = near cascade split (32.0)
    float4 postParams;          // x = bloom strength, y = sharpen strength, z = time of day factor, w = unused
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
// Real 3D Cloud Density Field (synchronized 1:1 with CPU 3D Cloud Mesh!)
// =========================================================================
float evalCloudDensityAt(float2 cloudXZ) {
    float2 p = cloudXZ * 0.0145;
    float n1 = valueNoise2D(p);
    float n2 = valueNoise2D(p * 2.25 + float2(19.3, 41.7));
    float d = n1 * 0.68 + n2 * 0.32;
    return smoothstep(0.50, 0.68, d);
}

float sampleRealCloudShadow(float3 worldPos, float3 sunDir, float time, float cloudAlt, float driftSpeed, float strength) {
    if (sunDir.y <= 0.03 || strength <= 0.001) {
        return 1.0;
    }
    float t = (cloudAlt - worldPos.y) / max(sunDir.y, 0.14);
    float2 hitXZ = worldPos.xz + sunDir.xz * t - float2(time * driftSpeed, time * driftSpeed * 0.32);

    float c = evalCloudDensityAt(hitXZ) * 0.40;
    c += evalCloudDensityAt(hitXZ + float2( 5.5,  0.0)) * 0.15;
    c += evalCloudDensityAt(hitXZ + float2(-5.5,  0.0)) * 0.15;
    c += evalCloudDensityAt(hitXZ + float2( 0.0,  5.5)) * 0.15;
    c += evalCloudDensityAt(hitXZ + float2( 0.0, -5.5)) * 0.15;

    return lerp(1.0, 1.0 - c * 0.80, strength);
}

// =========================================================================
// Physically-Based Rayleigh + Mie + Ozone Atmospheric Scattering (Linear HDR!)
// =========================================================================
float3 evalSunTransmittance(float sunY) {
    // Air mass optical depth approximation through Earth's atmosphere + ozone band
    float elev = max(sunY, -0.05);
    float airMass = 1.0 / (max(elev, 0.015) + 0.12 * pow(max(elev * 57.2958 + 3.8, 0.1), -1.253));
    float3 betaR = float3(0.058, 0.135, 0.331);
    float3 betaO = float3(0.034, 0.038, 0.004); // Ozone gives deep cobalt twilight blue!
    float3 betaM = float3(0.042, 0.042, 0.042);
    return exp(-(betaR + betaO * 0.65 + betaM) * airMass * 0.62);
}

float3 evalPhysicalSkyHDR(float3 dir, float3 sunDir) {
    float3 d = normalize(dir);
    float up = max(d.y, 0.0);
    float sunDot = dot(d, sunDir);
    float daylight = smoothstep(-0.14, 0.10, sunDir.y);
    float twilight = smoothstep(-0.18, 0.03, sunDir.y) * (1.0 - smoothstep(0.08, 0.32, sunDir.y));
    float goldenHour = smoothstep(-0.04, 0.08, sunDir.y) * (1.0 - smoothstep(0.18, 0.45, sunDir.y));

    // Optical depth along view ray
    float viewOptical = 1.0 / (up + 0.14);
    float horizonPow = pow(1.0 - up, 3.6);

    // Vibrant airy Image 2 cobalt-azure sky zenith -> crisp pale sky-blue horizon (zero muddy pink!)
    float3 sunTrans = evalSunTransmittance(sunDir.y);
    float3 zenithDay = float3(0.045, 0.24, 0.86) * (0.68 + 0.32 * clamp(sunDir.y * 1.8, 0.0, 1.0));
    float3 horizonDay = lerp(float3(0.34, 0.66, 0.98), float3(1.05, 0.62, 0.26), twilight * 0.65);

    // Deep @jj3maj cobalt-indigo night/twilight sky
    float3 zenithNight = float3(0.008, 0.018, 0.062);
    float3 horizonNight = float3(0.020, 0.036, 0.098);

    float3 zenith = lerp(zenithNight, zenithDay, daylight);
    float3 horizon = lerp(horizonNight, horizonDay, daylight);
    float3 rayleigh = lerp(zenith, horizon, pow(1.0 - up, 4.0));

    // Pure warm golden-amber glow around the solar azimuth (keeps surrounding sky crisp azure blue!)
    float sunAzimGlow = pow(max(sunDot, 0.0), 3.5) * horizonPow;
    rayleigh += float3(1.45, 0.88, 0.28) * (goldenHour * 0.85 + twilight * 0.65) * sunAzimGlow;
    rayleigh += float3(1.15, 0.46, 0.18) * twilight * 0.22 * horizonPow;

    // Henyey-Greenstein Mie forward scattering (luminous golden solar aureole)
    float g = 0.83;
    float g2 = g * g;
    float miePhase = (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * sunDot, 0.025), 1.5));
    float3 mieColor = lerp(float3(1.05, 0.95, 0.78), float3(1.55, 0.96, 0.32), max(goldenHour, twilight));
    float3 mie = mieColor * sunTrans * (miePhase * 0.34 + pow(max(sunDot, 0.0), 9.0) * 0.26) * daylight;

    // Subtle cool silver moonlight halo when sun is below horizon
    float3 moonDir = normalize(-sunDir);
    float night = smoothstep(0.06, -0.14, sunDir.y);
    float moonDot = max(dot(d, moonDir), 0.0);
    float3 moonGlow = float3(0.22, 0.34, 0.58) * (pow(moonDot, 16.0) * 0.25 + pow(moonDot, 220.0) * 1.4) * night;

    float3 sky = rayleigh * (0.85 + 0.15 * min(viewOptical * 0.25, 1.5)) + mie + moonGlow;

    if (d.y < 0.0) {
        float down = clamp(-d.y * 3.5, 0.0, 1.0);
        sky = lerp(horizon * 0.78, zenith * 0.14, down);
    }
    return max(sky, float3(0.0, 0.0, 0.0));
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

    // GGX Normal Distribution
    float denom = (ndoth * ndoth) * (a2 - 1.0) + 1.0;
    float D = a2 / max(PI * denom * denom, 0.0001);

    // Schlick-GGX Geometry
    float k = (r + 1.0);
    k = (k * k) * 0.125;
    float gv = ndotv / (ndotv * (1.0 - k) + k);
    float gl = ndotl / (ndotl * (1.0 - k) + k);
    float G = gv * gl;

    // Fresnel Schlick
    float3 F0 = lerp(float3(0.04, 0.04, 0.04), albedo, metallic);
    float3 F = F0 + (1.0 - F0) * pow(1.0 - hdotv, 5.0);

    float3 spec = (D * G * F) / max(4.0 * ndotv * ndotl, 0.001);
    float3 kD = (1.0 - F) * (1.0 - metallic);
    float3 diffuse = kD * albedo / PI;

    return (diffuse * PI + spec) * radiance * ndotl;
}

// =========================================================================
// Rotated 16-Tap Poisson Soft Shadow Maps + Fast Volumetric Lookup
// =========================================================================
float sampleCascadePoisson(
    Sampler2D shadowMap,
    float4x4 lightVP,
    float3 biasedPos,
    float2 screenPos,
    float spreadTexels,
    float depthBias
) {
    float4 lightClip = mul(lightVP, float4(biasedPos, 1.0));
    float3 ndc = lightClip.xyz / lightClip.w;
    float2 uv = ndc.xy * 0.5 + 0.5;
    if (uv.x < 0.005 || uv.x > 0.995 || uv.y < 0.005 || uv.y > 0.995 || ndc.z < 0.0 || ndc.z > 1.0) {
        return 1.0;
    }

    float currentDepth = ndc.z - depthBias;
    float angle = interleavedGradientNoise(screenPos) * 6.2831853;
    float s = sin(angle);
    float c = cos(angle);
    float2x2 rot = float2x2(c, -s, s, c);
    float2 radius = float2(spreadTexels / 2048.0, spreadTexels / 2048.0);

    float lit = 0.0;
    [unroll]
    for (int i = 0; i < 16; i++) {
        float2 offset = mul(rot, POISSON_DISK[i]) * radius;
        float mapDepth = shadowMap.SampleLevel(uv + offset, 0.0).r;
        lit += (currentDepth <= mapDepth) ? 1.0 : 0.0;
    }
    return lit * (1.0 / 16.0);
}

float sampleShadowFast(Sampler2D shadowMap, float4x4 lightVP, float3 worldPos) {
    float4 lightClip = mul(lightVP, float4(worldPos, 1.0));
    float3 ndc = lightClip.xyz / lightClip.w;
    float2 uv = ndc.xy * 0.5 + 0.5;
    if (uv.x < 0.005 || uv.x > 0.995 || uv.y < 0.005 || uv.y > 0.995 || ndc.z < 0.0 || ndc.z > 1.0) {
        return 1.0;
    }
    float mapDepth = shadowMap.SampleLevel(uv, 0.0).r;
    return (ndc.z - 0.0018 <= mapDepth) ? 1.0 : 0.0;
}
