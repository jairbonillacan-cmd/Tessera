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

    // Blazing HDR Solar Disk & Atmospheric Corona (triggers silky Dual-Kawase HDR Bloom!)
    float sunDot = dot(dir, sunDir);
    float daylight = smoothstep(-0.08, 0.08, sunDir.y);
    float3 sunTrans = evalSunTransmittance(sunDir.y);

    float cloudTier = uFrame.qualityParams.z;
    float cloudOccl = 1.0;
    if (sunDir.y > 0.04 && cloudTier >= 0.5) {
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

    float sunCore = smoothstep(0.9991, 0.99965, sunDot) * daylight;
    float sunCorona = pow(max(sunDot, 0.0), 420.0) * 3.8 * daylight * (0.35 + 0.65 * cloudOccl);
    float sunHalo = pow(max(sunDot, 0.0), 32.0) * 0.55 * daylight * (0.45 + 0.55 * cloudOccl);
    col += sunTrans * float3(22.0, 17.5, 11.5) * sunCore;
    col += sunTrans * float3(2.8, 1.9, 1.05) * (sunCorona + sunHalo);

    // Pale silver-blue Moon disk when sun drops below horizon
    float3 moonDir = normalize(-sunDir);
    float night = smoothstep(0.04, -0.14, sunDir.y);
    float moonDot = dot(dir, moonDir);
    float moonDisk = smoothstep(0.9992, 0.99955, moonDot) * night;
    col += float3(2.4, 2.8, 3.6) * moonDisk;

    // Delicate wispy high-altitude cirrus streaks (freezes 100% on pause; hidden when Clouds = Off!)
    if (dir.y > 0.03 && cloudTier >= 0.5) {
        float ct = 195.0 / dir.y;
        float2 skyUV = (dir.xz * ct + float2(t * 0.75, t * 0.18)) * 0.0042;
        float streak1 = fbm2D(float2(skyUV.x * 0.48, skyUV.y * 2.5));
        float streak2 = fbm2D(float2(skyUV.x * 1.15 + 11.3, skyUV.y * 4.2));
        float cirrus = smoothstep(0.54, 0.84, streak1 * 0.72 + streak2 * 0.28)
                     * smoothstep(0.03, 0.26, dir.y) * daylight;
        float3 cirrusCol = lerp(float3(1.15, 1.20, 1.28), sunTrans * float3(1.9, 1.1, 0.65), 1.0 - smoothstep(0.05, 0.42, sunDir.y));
        col = lerp(col, cirrusCol, cirrus * 0.38);
    }

    // Crisp multi-brightness twinkling stars at twilight & night
    if (night > 0.01 && dir.y > 0.05) {
        float2 starCell = floor(dir.xz / (dir.y + 0.35) * 165.0);
        float starVal = hash21(starCell);
        if (starVal > 0.9942) {
            float twinkle = 0.55 + 0.45 * sin(t * 3.2 + starVal * 720.0);
            float3 starTint = lerp(float3(0.85, 0.92, 1.0), float3(1.0, 0.88, 0.72), frac(starVal * 97.0));
            col += starTint * night * twinkle * 2.6;
        }
    }

    // Volumetric inside-cloud mist + deep turquoise underwater backdrop!
    col = applyInsideCloudFogTiered(col, uFrame.cameraPos.xyz, dir, 500.0, sunDir, t, cloudTier);
    col = applyUnderwaterFog(col, dir, 120.0, sunDir, t, uFrame.postParams.w);

    return float4(col, 1.0);
}
