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

    // Altitude-smart dissolve & distant horizon fade (solid alpha = 1.0 inside core body -> ZERO overdraw!)
    float nearFade = smoothstep(2.0, 12.5, camDist);
    float horizDist = length(inp.worldPos.xz - uFrame.cameraPos.xz);
    float maxFade = (layerIdx < 0.5) ? 310.0 : ((layerIdx < 1.5) ? 495.0 : 690.0);
    float farFade = 1.0 - smoothstep(maxFade * 0.58, maxFade, horizDist);

    // Layer 0 (Low Fair-Weather Cumulus, y=112..126) dissolves gracefully when soaring way up (y > 265..335)
    float altFade = (layerIdx < 0.5) ? (1.0 - smoothstep(265.0, 335.0, camY)) : 1.0;

    float finalAlpha = saturate(farFade * nearFade * altFade);
    if (finalAlpha < 0.015) {
        discard;
    }

    float daylight = smoothstep(-0.14, 0.14, L.y);
    float twilight = 1.0 - smoothstep(0.05, 0.42, L.y);
    float3 sunTrans = evalSunTransmittance(L.y);

    // Drift-locked continuous multi-octave cloud billow shading (turns seamless greedy slabs into fluffy cumulus!)
    float puffScale = (layerIdx < 0.5) ? 0.024 : ((layerIdx < 1.5) ? 0.015 : 0.011);
    float puffA = fbm2D(inp.cloudXZ * puffScale + float2(layerIdx * 17.3, layerIdx * 29.1));
    float puffB = valueNoise2D(inp.cloudXZ * (puffScale * 2.3) + float2(inp.height * 3.1, -inp.height * 2.4));
    float fluff = saturate(puffA * 0.68 + puffB * 0.32);

    // Sculptural multi-scattering volumetric cloud lighting:
    // - Warm cream-gold sunlit crowns (+Y & sun-facing sides)
    // - Silky cool sky-blue shaded undersides (-Y) with subtle cloud-thickness variation
    // - Forward-scattering silver-lining rim around the sun
    float ndotl = saturate(dot(N, L) * 0.52 + 0.48);
    float isUnderside = saturate(-N.y);
    float isCrown = saturate(N.y);
    float topMask = saturate(inp.height * 0.66 + isCrown * 0.38 + (fluff - 0.5) * 0.22);
    float powder = 1.0 - exp(-(0.48 + inp.height * 1.65 + fluff * 0.35) * 1.35);
    float silverLining = pow(saturate(dot(viewDir, L)), 5.0) * (0.70 + 0.90 * twilight) * daylight;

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
            uFrame.cloudParams.z * 0.52,
            cloudTier
        );
    }

    // Distinct per-layer palette:
    // - Layer 0: crisp airy cream-white cumulus
    // - Layer 1: majestic warm cream-gold crowns & rich sky-blue undersides
    // - Layer 2: luminous silky stratospheric altocumulus
    float3 crownTint = (layerIdx < 0.5)
        ? float3(1.78, 1.80, 1.84)
        : ((layerIdx < 1.5) ? float3(1.98, 1.88, 1.70) : float3(1.88, 1.92, 2.02));
    float3 litColor = lerp(crownTint, sunTrans * float3(2.85, 1.58, 0.86), twilight * 0.82)
                    * (0.09 + 0.91 * daylight) * lerp(0.62, 1.0, upperShadow);

    float3 skyAmb = evalPhysicalSkyHDR(float3(0.0, 0.50, 0.0), L);
    float3 baseShadeDay = lerp(
        skyAmb * float3(0.56, 0.64, 0.78) + float3(0.24, 0.30, 0.42) * daylight,
        float3(0.36, 0.24, 0.44),
        twilight * daylight * 0.62
    );
    // Undersides stay luminous sky-blue/silver (never dark muddy grey) with soft pillowy variation!
    float3 undersideCol = lerp(baseShadeDay * 0.88, litColor * 0.72, saturate(0.28 + fluff * 0.36 + silverLining * 0.35));
    float3 nightShade = float3(0.025, 0.040, 0.088);
    float3 shadeColor = lerp(nightShade, lerp(baseShadeDay, undersideCol, isUnderside * 0.72), daylight);

    float lightMix = saturate((topMask * 0.58 + ndotl * 0.48) * powder);
    float3 col = lerp(shadeColor, litColor, lightMix);
    col += sunTrans * float3(2.65, 1.82, 1.05) * silverLining * (0.48 + 0.32 * (1.0 - isCrown));

    // Blend seamlessly into physical atmospheric sky at distance (and give high Layer 2 an airy
    // stratospheric presence when viewed from far below, sharpening crisply as you climb!)
    float3 skyCol = evalPhysicalSkyHDR(viewDir, L);
    if (layerIdx > 1.5 && camY < 355.0) {
        float climbCrisp = smoothstep(40.0, 310.0, camY);
        float stratosphericPresence = lerp(0.70, 0.96, climbCrisp);
        col = lerp(skyCol, col, stratosphericPresence);
    }
    col = lerp(skyCol, col, smoothstep(0.0, 0.85, farFade));

    // Apply volumetric inside-cloud mist & underwater fog seamlessly!
    col = applyInsideCloudFogTiered(col, uFrame.cameraPos.xyz, viewDir, camDist, L, uFrame.cameraPos.w, cloudTier);
    col = applyUnderwaterFog(col, viewDir, camDist, L, uFrame.cameraPos.w, uFrame.postParams.w);

    return float4(col, finalAlpha);
}
