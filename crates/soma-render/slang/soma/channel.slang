import soma.scene;

static const uint POSITIVE_INFINITY = 0x7F800000;

public enum Channel : uint
{
    Depth = 0,
    NormalGeometric = 1,
}

public uint4 channelValue(Channel channel, SurfacePoint point)
{
    switch (channel)
    {
    case Channel.Depth:
        return uint4(asuint(point.distance), 0, 0, 0);
    case Channel.NormalGeometric:
        return uint4(asuint(point.geometricNormal), 0);
    default:
        return uint4(0);
    }
}

public uint4 channelValueWithoutHit(Channel channel)
{
    return channel == Channel.Depth ? uint4(POSITIVE_INFINITY, 0, 0, 0) : uint4(0);
}
