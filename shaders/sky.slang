// Devand Engine - Physically-Based HDR Atmospheric Sky Dome + Blazing Solar Disk + Moon + Cirrus + Stars
// Transitions cleanly into deep luminous turquoise water column when camera is submerged underwater!
import common;

[[vk::binding(0, 0)]] ConstantBuffer<FrameUniforms> uFrame;

struct VSOutput {
    float4 clipPos : SV_Position;
    float2 ndc     : TEXCOORD0;
};

[shader("vertex")]
VSOutput vsMain(uint vertexId : SV_VertexID) {
    VSOutput outv;
    float2 pos = float2((vertexId == 2u) ? 3.0 : -1.0, (vertexId == 1u) ? 3.0 : -1.0);
    outv.clipPos = float4(pos, 0.99999, 1.0);
    outv.ndc = pos;
    return outv;
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    float4 farWorld = mul(uFrame.invViewProj, float4(inp.ndc, 1.0, 1.0));
    farWorld /= farWorld.w;
    float3 dir = normalize(farWorld.xyz - uFrame.cameraPos.xyz);
    float3 sunDir = normalize(uFrame.sunDir.xyz);
    float t = uFrame.cameraPos.w;

    float3 col = evalPhysicalSkyHDR(dir, sunDir);

    // Crisp Natural HDR Solar Disk & Subtle Optical Corona
    float sunDot = dot(dir, sunDir);
    float daylight = smoothstep(-0.08, 0.08, sunDir.y);
    float3 sunColor = evalNaturalSunColor(sunDir.y);

    float cloudTier = uFrame.qualityParams.z;
    float cloudOccl = 1.0;
    if (sunDir.y > 0.04 && cloudTier >= 0.5 && sunDot > 0.65) {
        cloudOccl = sampleRealCloudShadowTiered(
            uFrame.cameraPos.xyz,
            sunDir,
            t,
            uFrame.cloudParams.x,
            uFrame.cloudParams.y,
            uFrame.cloudParams.z,
            cloudTier
        );
    }

    float sunCore = smoothstep(0.99918, 0.99970, sunDot) * daylight;
    float sunCorona = pow(max(sunDot, 0.0), 520.0) * 2.25 * daylight * (0.35 + 0.65 * cloudOccl);
    float sunAureole = pow(max(sunDot, 0.0), 76.0) * 0.42 * daylight * (0.42 + 0.58 * cloudOccl);
    float sunHalo = pow(max(sunDot, 0.0), 18.0) * 0.16 * daylight * (0.48 + 0.52 * cloudOccl);
    col += sunColor * float3(11.8, 10.9, 9.5) * sunCore;
    col += sunColor * float3(1.68, 1.48, 1.16) * (sunCorona + sunAureole + sunHalo);

    // Pale silver-blue Moon disk & gentle night halo when sun drops below horizon
    float3 moonDir = normalize(-sunDir);
    float night = smoothstep(0.04, -0.14, sunDir.y);
    float duskStars = smoothstep(0.09, -0.10, sunDir.y);
    float moonDot = dot(dir, moonDir);
    float moonDisk = smoothstep(0.9992, 0.99956, moonDot) * night;
    float moonRim = pow(max(moonDot, 0.0), 64.0) * 0.22 * night;
    col += float3(2.1, 2.45, 3.1) * moonDisk + float3(0.45, 0.62, 0.92) * moonRim;

    // Delicate wispy high-altitude cirrus streaks (freezes 100% on pause; hidden when Clouds = Off or Fast shaders!)
    if (dir.y > 0.03 && cloudTier >= 0.5 && uFrame.qualityParams.x >= 0.5) {
        float ct = 195.0 / dir.y;
        float2 skyUV = (dir.xz * ct + float2(t * 0.75, t * 0.18)) * 0.0042;
        float streak1 = fbm2D(float2(skyUV.x * 0.48, skyUV.y * 2.5));
        float streak2 = fbm2D(float2(skyUV.x * 1.15 + 11.3, skyUV.y * 4.2));
        float cirrus = smoothstep(0.54, 0.84, streak1 * 0.72 + streak2 * 0.28)
                     * smoothstep(0.03, 0.26, dir.y) * daylight;
        float sunsetWarm = 1.0 - smoothstep(0.06, 0.22, sunDir.y);
        float3 cirrusCol = lerp(float3(0.94, 0.99, 1.08), sunColor * float3(1.28, 0.84, 0.52), sunsetWarm);
        col = lerp(col, cirrusCol, cirrus * 0.24);
    }

    // Crisp multi-magnitude starry dusk & night sky (primary constellations + fine starfield!)
    if (duskStars > 0.01 && dir.y > 0.04) {
        float elevMask = smoothstep(0.04, 0.28, dir.y);
        float2 skyProj = dir.xz / (dir.y + 0.34);

        // Layer A: Bright primary constellation stars (visible early at dusk!)
        float2 cellA = floor(skyProj * 145.0);
        float2 localA = frac(skyProj * 145.0) - 0.5;
        float hA = hash21(cellA);
        if (hA > 0.9928) {
            float2 jitter = (float2(frac(hA * 173.1), frac(hA * 319.7)) - 0.5) * 0.52;
            float starDist = length(localA - jitter);
            float pointDot = smoothstep(0.26, 0.04, starDist);
            float twinkle = 0.62 + 0.38 * sin(t * 2.8 + hA * 720.0);
            float3 starTint = lerp(float3(0.80, 0.90, 1.05), float3(1.05, 0.88, 0.68), frac(hA * 97.0));
            col += starTint * duskStars * elevMask * pointDot * twinkle * 3.1;
        }

        // Layer B: Crisp faint background starfield (emerges deeper into night!)
        if (night > 0.05) {
            float2 cellB = floor(skyProj * 290.0 + float2(31.7, 17.3));
            float hB = hash21(cellB);
            if (hB > 0.9935) {
                float twinkleB = 0.68 + 0.32 * sin(t * 3.9 + hB * 940.0);
                float3 faintTint = lerp(float3(0.76, 0.86, 1.0), float3(1.0, 0.92, 0.82), frac(hB * 53.0));
                col += faintTint * night * elevMask * twinkleB * 1.15;
            }
        }
    }

    // Volumetric inside-cloud mist + deep turquoise underwater backdrop!
    col = applyInsideCloudFogTiered(col, uFrame.cameraPos.xyz, dir, 500.0, sunDir, t, cloudTier);
    col = applyUnderwaterFog(col, dir, 120.0, sunDir, t, uFrame.postParams.w);

    return float4(col, 1.0);
}
