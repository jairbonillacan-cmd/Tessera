// Devand Engine - Lit Articulated Voxel Explorer & Detailed 3D Held Object Shader (Linear HDR!)
import common;

[[vk::binding(0, 0)]] ConstantBuffer<FrameUniforms> uFrame;
[[vk::binding(2, 0)]] Sampler2D uShadowNear;
[[vk::binding(3, 0)]] Sampler2D uShadowFar;

struct VSInput {
    [[vk::location(0)]] float3 pos    : POSITION;
    [[vk::location(1)]] float3 normal : NORMAL;
    [[vk::location(2)]] float4 color  : COLOR0; // rgb = linear albedo, a = emissive factor (0..1)
};

struct VSOutput {
    float4 clipPos  : SV_Position;
    float3 worldPos : TEXCOORD0;
    float3 normal   : TEXCOORD1;
    float4 color    : COLOR0;
};

[shader("vertex")]
VSOutput vsMain(VSInput inp) {
    VSOutput outv;
    outv.clipPos = mul(uFrame.viewProj, float4(inp.pos, 1.0));
    outv.worldPos = inp.pos;
    outv.normal = inp.normal;
    outv.color = inp.color;
    return outv;
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    float3 N = normalize(inp.normal);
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
    float playerSky  = clamp(uFrame.qualityParams.w, 0.0, 1.0);

    // Strict underground skylight gating so held items & avatar darken naturally inside
    // sealed caves (Y = -287) instead of glowing with surface sunlight!
    float sunSkyGate = smoothstep(0.02, 0.20, playerSky);
    float skyAmbGate = pow(playerSky, 1.45);

    float3 albedo = inp.color.rgb;
    float emissive = inp.color.a;

    float daylight = smoothstep(-0.10, 0.14, L.y);
    float3 sunTrans = evalSunTransmittance(L.y);
    float3 sunRad = sunTrans * float3(2.05, 1.80, 1.45) * sunIntensity * daylight;

    float cosTheta = saturate(dot(N, L));
    float sinTheta = sqrt(max(1.0 - cosTheta * cosTheta, 0.0));
    float geomShadow = (sunSkyGate > 0.001 && shadowTier >= 0.5)
        ? sampleCascadeTiered(
            uShadowNear,
            uFrame.lightViewProjNear,
            inp.worldPos + N * (0.018 + 0.024 * sinTheta),
            inp.clipPos.xy,
            1.85,
            0.00045,
            shadowTier
        )
        : ((shadowTier < 0.5) ? 1.0 : 0.0);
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

    float hemi = N.y * 0.5 + 0.5;
    float3 skyAmb = evalPhysicalSkyHDR(float3(0.0, 0.65, 0.0), L) * (0.28 + 0.16 * daylight) * skyAmbGate;
    float3 groundAmb = float3(0.14, 0.11, 0.08) * (0.40 + 0.60 * daylight) * skyAmbGate;
    float3 caveMin = float3(0.0020, 0.0022, 0.0030);
    float3 ambient = caveMin + lerp(groundAmb, skyAmb, hemi);

    float3 direct = evalDirectPBR(N, V, L, albedo, 0.62, 0.05, sunRad * shadow);
    float rim = pow(1.0 - saturate(dot(N, V)), 3.2) * (0.14 + 0.22 * shadow) * daylight * sunSkyGate;
    float3 color = albedo * ambient + direct + sunRad * rim * 0.24;

    // Gentle sunlit underwater caustics on avatar & held objects while submerged under open sky!
    if (shaderTier >= 0.5 && underwater > 0.01 && daylight > 0.02 && sunSkyGate > 0.01) {
        float caust = evalUnderwaterCaustics(inp.worldPos, L, t);
        color += albedo * float3(0.30, 0.92, 1.02) * caust * saturate(N.y * 0.6 + 0.4) * daylight * underwater * sunSkyGate * 0.85;
    }

    // Dynamic warm point lights (ALWAYS active even inside pitch-dark caves!)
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
        float atten = pow(saturate(1.0 - normDist * normDist), 1.80) / (1.0 + 0.22 * distSq);
        float flicker = 0.965 + 0.035 * sin(t * 5.6 + lPos.x * 1.9 + lPos.z * 2.7);
        float wrap = saturate((dot(N, lDir) + 0.52) / 1.52);
        float3 lRad = uFrame.lights[i].colorIntensity.rgb * uFrame.lights[i].colorIntensity.w * flicker * atten;
        float3 pbrL = evalDirectPBR(N, V, lDir, albedo, 0.56, 0.06, lRad * 0.45);
        color += pbrL + albedo * lRad * wrap * 0.85;
    }

    // Held Amber Lantern & Stone Lantern Post crystal core bloom gloriously even in total darkness!
    if (emissive > 0.01) {
        color += albedo * emissive * 5.2;
    }

    color = applyInsideCloudFogTiered(color, uFrame.cameraPos.xyz, -V, camDist, L, t, cloudTier);
    color = applyUnderwaterFog(color, -V, camDist, L, t, underwater);

    return float4(color, 1.0);
}
