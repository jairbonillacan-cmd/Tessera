// Devand Engine - 3-Layer Real 3D Isometric Floating Cloud Shader (Linear HDR!)
// Synchronized 1:1 with `sampleRealCloudShadow` & `applyInsideCloudFog`!
// Double-sided with soft camera proximity blend so flying INTO a cloud feels seamless & volumetric!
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
};

[shader("vertex")]
VSOutput vsMain(VSInput inp) {
    VSOutput outv;
    float3 worldPos = inp.pos + pc.offsetAndLayer.xyz;
    outv.clipPos = mul(uFrame.viewProj, float4(worldPos, 1.0));
    outv.worldPos = worldPos;
    outv.normal = inp.normal;
    outv.height = inp.height;
    return outv;
}

[shader("fragment")]
float4 fsMain(VSOutput inp, bool isFrontFace : SV_IsFrontFace) : SV_Target0 {
    float3 N = normalize(inp.normal) * (isFrontFace ? 1.0 : -1.0);
    float3 L = normalize(uFrame.sunDir.xyz);
    float3 toCam = uFrame.cameraPos.xyz - inp.worldPos;
    float camDist = length(toCam);
    float3 V = toCam / max(camDist, 0.0001);
    float layerIdx = pc.offsetAndLayer.w;

    float daylight = smoothstep(-0.14, 0.14, L.y);
    float twilight = 1.0 - smoothstep(0.05, 0.42, L.y);
    float3 sunTrans = evalSunTransmittance(L.y);

    // Sculptural multi-scattering volumetric cloud lighting (bright HDR crowns + silver-lining rim!)
    float ndotl = saturate(dot(N, L) * 0.56 + 0.44);
    float topMask = saturate(inp.height * 0.72 + max(N.y, 0.0) * 0.36);
    float powder = 1.0 - exp(-(0.42 + inp.height * 1.85) * 1.45);
    float silverLining = pow(saturate(dot(-V, L)), 4.5) * (0.75 + 0.85 * twilight) * daylight;

    // Upper cloud decks cast real subtle shadows onto lower cloud decks!
    float upperShadow = 1.0;
    if (layerIdx < 1.5 && L.y > 0.05) {
        upperShadow = sampleRealCloudShadow(
            inp.worldPos + float3(0.0, 2.0, 0.0),
            L,
            uFrame.cameraPos.w,
            uFrame.cloudParams.x,
            uFrame.cloudParams.y,
            uFrame.cloudParams.z * 0.55
        );
    }

    // Distinct per-layer visual character (Layer 0: airy misty; Layer 1: bold dense cumulus; Layer 2: silky high deck)
    float layerAlpha = (layerIdx < 0.5) ? 0.84 : ((layerIdx < 1.5) ? 0.95 : 0.74);
    float layerBright = (layerIdx < 0.5) ? 0.94 : ((layerIdx < 1.5) ? 1.06 : 1.12);

    float3 litColor = lerp(float3(1.85, 1.82, 1.78), sunTrans * float3(2.8, 1.52, 0.82), twilight * 0.82)
                    * (0.08 + 0.92 * daylight) * layerBright * lerp(0.58, 1.0, upperShadow);
    float3 skyTint = evalPhysicalSkyHDR(float3(0.0, 0.45, 0.0), L);
    float3 shadeColor = lerp(
        skyTint * 0.48 + float3(0.03, 0.05, 0.12),
        float3(0.32, 0.20, 0.38),
        twilight * daylight * 0.65
    );

    float3 col = lerp(shadeColor, litColor, saturate(topMask * 0.62 + ndotl * 0.46) * powder);
    col += sunTrans * float3(2.8, 1.85, 1.05) * silverLining * 0.68;

    // Softly dissolve polygon edges right next to the camera so entering a cloud feels purely volumetric!
    float nearFade = smoothstep(2.5, 14.0, camDist);
    float horizDist = length(inp.worldPos.xz - uFrame.cameraPos.xz);
    float maxFade = (layerIdx < 0.5) ? 260.0 : ((layerIdx < 1.5) ? 430.0 : 590.0);
    float farFade = 1.0 - smoothstep(maxFade * 0.55, maxFade, horizDist);

    float3 viewDir = normalize(inp.worldPos - uFrame.cameraPos.xyz);
    float3 skyCol = evalPhysicalSkyHDR(viewDir, L);
    col = lerp(skyCol, col, farFade);

    // Apply volumetric inside-cloud mist if the camera is currently inside a cloud!
    col = applyInsideCloudFog(col, uFrame.cameraPos.xyz, viewDir, camDist, L, uFrame.cameraPos.w);

    return float4(col, saturate(farFade * nearFade * layerAlpha));
}
