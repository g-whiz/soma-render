import soma.scene;

static const uint POSITIVE_INFINITY = 0x7F800000;

public enum Channel : uint
{
    Depth = 0,
    NormalGeometric = 1,
    NormalSmooth = 2,
    NormalShading = 3,
    NormalTangent = 4,
    Position = 5,
    Tangent = 6,
    Uv = 7,
    Barycentrics = 8,
    Facing = 9,
    Material = 10,
    Object = 11,
    Instance = 12,
    Primitive = 13,
}

public uint4 channelValue(Channel channel, SurfacePoint point)
{
    switch (channel)
    {
    case Channel.Depth:
        return uint4(asuint(point.distance), 0, 0, 0);
    case Channel.NormalGeometric:
        return uint4(asuint(point.geometricNormal), 0);
    case Channel.NormalSmooth:
        return uint4(asuint(point.smoothNormal), 0);
    case Channel.NormalShading:
        return uint4(asuint(point.shadingNormal), 0);
    case Channel.NormalTangent:
        return uint4(asuint(float3(0.0, 0.0, 1.0)), 0);
    case Channel.Position:
        return uint4(asuint(point.position), 1);
    case Channel.Tangent:
        return uint4(asuint(point.tangent), 0);
    case Channel.Uv:
        return uint4(asuint(point.uv), 0, 0);
    case Channel.Barycentrics:
        return uint4(asuint(point.barycentrics), 0, 0);
    case Channel.Facing:
        return uint4(point.isFront ? 1 : 2, 0, 0, 0);
    case Channel.Material:
        return uint4(point.material, 0, 0, 0);
    case Channel.Object:
        return uint4(point.object, 0, 0, 0);
    case Channel.Instance:
        return uint4(point.instance, 0, 0, 0);
    case Channel.Primitive:
        return uint4(point.sourceFace + 1, 0, 0, 0);
    default:
        return uint4(0);
    }
}

public uint4 channelValueWithoutHit(Channel channel)
{
    return channel == Channel.Depth ? uint4(POSITIVE_INFINITY, 0, 0, 0) : uint4(0);
}
