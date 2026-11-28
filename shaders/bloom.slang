// Devand Engine - Physically-Based Dual-Kawase HDR Bloom (Karis Firefly-Free Downsample + Tent Upsample)

[[vk::binding(0, 0)]] Sampler2D uSrcTex;

struct BloomPush {
    float4 texelAndMode; // xy = 1.0 / srcResolution, z = threshold (on mip 0), w = knee / radius
};
[[vk::push_constant]] BloomPush pc;

struct VSOutput {
    float4 clipPos : SV_Position;
    float2 uv      : TEXCOORD0;
};

[shader("vertex")]
VSOutput vsFull(uint vertexId : SV_VertexID) {
    VSOutput outv;
    float2 pos = float2((vertexId == 2u) ? 3.0 : -1.0, (vertexId == 1u) ? 3.0 : -1.0);
    outv.clipPos = float4(pos, 0.0, 1.0);
    outv.uv = pos * 0.5 + 0.5;
    return outv;
}

float luma(float3 c) {
    return dot(c, float3(0.2126, 0.7152, 0.0722));
}

float3 softThreshold(float3 c, float threshold, float knee) {
    if (threshold <= 0.0) {
        return c;
    }
    float br = max(max(c.r, c.g), c.b);
    float rq = clamp(br - threshold + knee, 0.0, 2.0 * knee);
    rq = (rq * rq) / max(4.0 * knee, 0.0001);
    float weight = max(rq, br - threshold) / max(br, 0.0001);
    return c * max(weight, 0.0);
}

// 13-tap COD:AW downsample filter with Karis weighting on pass 0 to prevent shimmering HDR fireflies
[shader("fragment")]
float4 fsDownsample(VSOutput inp) : SV_Target0 {
    float2 uv = inp.uv;
    float2 tx = pc.texelAndMode.xy;
    float thresh = pc.texelAndMode.z;
    float knee = pc.texelAndMode.w;

    float3 a = uSrcTex.Sample(uv + float2(-2.0,  2.0) * tx).rgb;
    float3 b = uSrcTex.Sample(uv + float2( 0.0,  2.0) * tx).rgb;
    float3 c = uSrcTex.Sample(uv + float2( 2.0,  2.0) * tx).rgb;
    float3 d = uSrcTex.Sample(uv + float2(-2.0,  0.0) * tx).rgb;
    float3 e = uSrcTex.Sample(uv).rgb;
    float3 f = uSrcTex.Sample(uv + float2( 2.0,  0.0) * tx).rgb;
    float3 g = uSrcTex.Sample(uv + float2(-2.0, -2.0) * tx).rgb;
    float3 h = uSrcTex.Sample(uv + float2( 0.0, -2.0) * tx).rgb;
    float3 i = uSrcTex.Sample(uv + float2( 2.0, -2.0) * tx).rgb;

    float3 j = uSrcTex.Sample(uv + float2(-1.0,  1.0) * tx).rgb;
    float3 k = uSrcTex.Sample(uv + float2( 1.0,  1.0) * tx).rgb;
    float3 l = uSrcTex.Sample(uv + float2(-1.0, -1.0) * tx).rgb;
    float3 m = uSrcTex.Sample(uv + float2( 1.0, -1.0) * tx).rgb;

    float3 g0 = (j + k + l + m) * 0.25;
    float3 g1 = (a + b + d + e) * 0.25;
    float3 g2 = (b + c + e + f) * 0.25;
    float3 g3 = (d + e + g + h) * 0.25;
    float3 g4 = (e + f + h + i) * 0.25;

    float3 result;
    if (thresh > 0.0) {
        g0 = softThreshold(g0, thresh, knee);
        g1 = softThreshold(g1, thresh, knee);
        g2 = softThreshold(g2, thresh, knee);
        g3 = softThreshold(g3, thresh, knee);
        g4 = softThreshold(g4, thresh, knee);

        float w0 = 0.5 / (1.0 + luma(g0));
        float w1 = 0.125 / (1.0 + luma(g1));
        float w2 = 0.125 / (1.0 + luma(g2));
        float w3 = 0.125 / (1.0 + luma(g3));
        float w4 = 0.125 / (1.0 + luma(g4));
        result = (g0 * w0 + g1 * w1 + g2 * w2 + g3 * w3 + g4 * w4) / max(w0 + w1 + w2 + w3 + w4, 0.0001);
    } else {
        result = g0 * 0.5 + (g1 + g2 + g3 + g4) * 0.125;
    }

    return float4(max(result, float3(0.0, 0.0, 0.0)), 1.0);
}

// 9-tap tent filter upsample (additively blended onto the next finer bloom mip!)
[shader("fragment")]
float4 fsUpsample(VSOutput inp) : SV_Target0 {
    float2 uv = inp.uv;
    float2 tx = pc.texelAndMode.xy * pc.texelAndMode.w;

    float3 sum = float3(0.0, 0.0, 0.0);
    sum += uSrcTex.Sample(uv + float2(-tx.x,  tx.y)).rgb * 1.0;
    sum += uSrcTex.Sample(uv + float2(  0.0,  tx.y)).rgb * 2.0;
    sum += uSrcTex.Sample(uv + float2( tx.x,  tx.y)).rgb * 1.0;

    sum += uSrcTex.Sample(uv + float2(-tx.x,   0.0)).rgb * 2.0;
    sum += uSrcTex.Sample(uv).rgb                        * 4.0;
    sum += uSrcTex.Sample(uv + float2( tx.x,   0.0)).rgb * 2.0;

    sum += uSrcTex.Sample(uv + float2(-tx.x, -tx.y)).rgb * 1.0;
    sum += uSrcTex.Sample(uv + float2(  0.0, -tx.y)).rgb * 2.0;
    sum += uSrcTex.Sample(uv + float2( tx.x, -tx.y)).rgb * 1.0;

    return float4(sum * (1.0 / 16.0), 1.0);
}
