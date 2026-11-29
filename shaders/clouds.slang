// Devand Engine - 3-Layer Altitude-Smart Greedy-Merged 3D Volumetric Cloud Shader (Linear HDR!)
// Rendered with CullModeFlags::BACK + depth_write_enable(true) + solid cloud body (alpha = 1.0)
// to eliminate internal overdraw & waffle/grid artifacts permanently!
// Synchronized 1:1 with `crates/devand_render/src/clouds.rs` & `shaders/common.slang`.
import common;

[[vk::binding(0, 0)]] ConstantBuffer<FrameUniforms> uFrame;

struct CloudPush {
    float4 offsetAndLayer; // xyz = wind drift, w = cloud layer index (0 = Low, 1 = Mid, 2 = High)
};
[[vk::push_constant]] CloudPush pc;

struct VSInput {
    [[vk::location(0)]] float3 pos    : POSITION;
    [[vk::location(1)]] float3 normal : NORMAL;
    [[vk::location(2)]] float  height : TEXCOORD0;
};

struct VSOutput {
    float4 clipPos  : SV_Position;
    float3 worldPos : TEXCOORD0;
    float3 normal   : TEXCOORD1;
    float  height   : TEXCOORD2;
    float2 cloudXZ  : TEXCOORD3; // Drift-locked local cloud XZ for zero-swim volumetric shading!
};

[shader("vertex")]
VSOutput vsMain(VSInput inp) {
    VSOutput outv;
    float3 worldPos = inp.pos + pc.offsetAndLayer.xyz;
    outv.clipPos = mul(uFrame.viewProj, float4(worldPos, 1.0));
    outv.worldPos = worldPos;
    outv.normal = inp.normal;
    outv.height = inp.height;
    outv.cloudXZ = inp.pos.xz;
    return outv;
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    float3 N = normalize(inp.normal);
    float3 L = normalize(uFrame.sunDir.xyz);
    float3 toCam = uFrame.cameraPos.xyz - inp.worldPos;
    float camDist = length(toCam);
    float3 V = toCam / max(camDist, 0.0001);
    float3 viewDir = -V;
    float layerIdx = pc.offsetAndLayer.w;
    float camY = uFrame.cameraPos.y;

    // Altitude-smart dissolve & distant horizon fade (strictly finishes inside mesh radius even off-center!)
    float nearFade = smoothstep(2.0, 12.5, camDist);
    float horizDist = length(inp.worldPos.xz - uFrame.cameraPos.xz);
    float maxFade = (layerIdx < 0.5) ? 430.0 : ((layerIdx < 1.5) ? 550.0 : 620.0);
    float farFade = 1.0 - smoothstep(maxFade * 0.60, maxFade, horizDist);

    // Layer 0 (Low Fair-Weather Cumulus, y=94..112.2) dissolves gracefully when soaring way up (y > 265..335)
    float altFade = (layerIdx < 0.5) ? (1.0 - smoothstep(265.0, 335.0, camY)) : 1.0;

    float finalAlpha = saturate(farFade * smoothstep(0.02, 0.28, farFade) * nearFade * altFade);
    if (finalAlpha < 0.015) {
        discard;
    }

    float daylight = smoothstep(-0.14, 0.14, L.y);
    // Reserve warm rose/gold cloud tinting strictly for true sunrise/sunset (< 13 deg!)
    float twilight = 1.0 - smoothstep(0.05, 0.22, L.y);
    float3 sunColor = evalNaturalSunColor(L.y);

    // Drift-locked continuous multi-octave cloud billow shading (turns 5-tier greedy slabs into fluffy cumulus!)
    float puffScale = (layerIdx < 0.5) ? 0.024 : ((layerIdx < 1.5) ? 0.015 : 0.011);
    float puffA = fbm2D(inp.cloudXZ * puffScale + float2(layerIdx * 17.3, layerIdx * 29.1));
    float puffB = valueNoise2D(inp.cloudXZ * (puffScale * 2.4) + float2(inp.height * 3.4, -inp.height * 2.6));
    float billowLobe = min(abs(puffB * 2.0 - 1.0) * 1.40, 1.0);
    float fluff = saturate(puffA * 0.62 + (puffB * 0.55 + billowLobe * 0.45) * 0.38);

    // Sculpted Cleft Ambient Occlusion in lower cloud hollows & vertical step creases:
    float ndotl = saturate(dot(N, L) * 0.42 + 0.58);
    float isUnderside = saturate(-N.y);
    float isCrown = saturate(N.y);
    float isSide = saturate(1.0 - abs(N.y));
    float vertSmooth = smoothstep(0.0, 1.0, inp.height);
    float lowerHollow = saturate((1.0 - smoothstep(0.0, 0.58, inp.height)) * (0.52 + 0.48 * isSide));
    float cleftAo = lerp(1.0, lerp(0.68, 0.96, fluff), lowerHollow)
                  * lerp(0.84, 1.0, smoothstep(0.0, 0.34, inp.height) * 0.74 + isCrown * 0.26);

    float topMask = saturate(vertSmooth * 0.68 + isCrown * 0.26 + (fluff - 0.5) * 0.22);
    float powder = 1.0 - exp(-(0.54 + vertSmooth * 1.48 + fluff * 0.36) * 1.30);

    // Dual-Lobe Henyey-Greenstein Silver Lining facing the sun (forward rim peak + soft back-scatter lobe!)
    float sunCos = dot(viewDir, L);
    float hgFwd  = (1.0 - 0.80 * 0.80) / max(4.0 * PI * pow(max(1.0 + 0.6400 - 1.60 * sunCos, 0.055), 1.5), 0.01);
    float hgBack = (1.0 - 0.25 * 0.25) / max(4.0 * PI * pow(max(1.0 + 0.0625 + 0.50 * sunCos, 0.120), 1.5), 0.01);
    float dualHg = clamp(hgFwd, 0.0, 2.20) * 0.76 + hgBack * 0.24;
    float hgRim  = pow(saturate(sunCos), 16.0);
    float edgeSoftness = saturate(1.0 - isCrown * 0.38) * (0.46 + 0.54 * fluff) * lerp(1.12, 0.82, vertSmooth);
    float silverLining = (dualHg * 0.28 + hgRim * 0.68) * edgeSoftness * (0.64 + 0.68 * twilight) * daylight;

    // Upper cloud decks cast real subtle shadows onto lower decks!
    float cloudTier = uFrame.qualityParams.z;
    float upperShadow = 1.0;
    if (layerIdx < 1.5 && L.y > 0.05 && cloudTier >= 1.5) {
        upperShadow = sampleRealCloudShadowTiered(
            inp.worldPos + float3(0.0, 2.5, 0.0),
            L,
            uFrame.cameraPos.w,
            uFrame.cloudParams.x,
            uFrame.cloudParams.y,
            uFrame.cloudParams.z * 0.50,
            cloudTier
        );
    }

    // Sculpted snowy-white sunlit cloud crowns vs rich cerulean-indigo shadow bellies (below 1.78 bloom!):
    float3 crownTint = (layerIdx < 0.5)
        ? float3(1.48, 1.49, 1.52)
        : ((layerIdx < 1.5) ? float3(1.54, 1.54, 1.56) : float3(1.46, 1.48, 1.54));
    float3 litColor = lerp(crownTint, sunColor * float3(1.58, 1.00, 0.62), twilight * 0.76)
                    * (0.10 + 0.90 * daylight) * lerp(0.70, 1.0, upperShadow);

    float3 skyAmb = evalPhysicalSkyHDR(float3(0.0, 0.52, 0.0), L);
    float3 baseShadeDay = lerp(
        skyAmb * float3(0.54, 0.68, 0.98) + float3(0.14, 0.24, 0.44) * daylight,
        float3(0.28, 0.22, 0.42),
        twilight * daylight * 0.60
    );
    float3 undersideCol = lerp(baseShadeDay * 0.86, litColor * 0.70, saturate(0.20 + fluff * 0.30 + silverLining * 0.24));
    float3 nightShade = float3(0.018, 0.032, 0.072);
    float3 shadeColor = lerp(nightShade, lerp(baseShadeDay, undersideCol, isUnderside * 0.70), daylight) * cleftAo;

    float lightMix = smoothstep(0.08, 0.92, saturate((topMask * 0.58 + ndotl * 0.46) * powder * lerp(0.80, 1.0, cleftAo)));
    float3 col = lerp(shadeColor, litColor, lightMix);
    col += sunColor * float3(0.82, 0.80, 0.74) * silverLining * (0.50 + 0.34 * (1.0 - vertSmooth * 0.45));

    // Exact physical sky dome blending (prevents horizon haze tinting overhead zenith clouds!)
    float3 hazeCol = evalPhysicalSkyHDR(viewDir, L);
    if (layerIdx > 1.5 && camY < 355.0) {
        float climbCrisp = smoothstep(40.0, 310.0, camY);
        float stratosphericPresence = lerp(0.68, 0.96, climbCrisp);
        col = lerp(hazeCol, col, stratosphericPresence);
    }
    float horizonBlend = pow(smoothstep(0.0, 0.94, farFade), 0.78);
    col = lerp(hazeCol, col, horizonBlend);

    // Apply volumetric inside-cloud mist & underwater fog seamlessly!
    col = applyInsideCloudFogTiered(col, uFrame.cameraPos.xyz, viewDir, camDist, L, uFrame.cameraPos.w, cloudTier);
    col = applyUnderwaterFog(col, viewDir, camDist, L, uFrame.cameraPos.w, uFrame.postParams.w);

    return float4(col, finalAlpha);
}
