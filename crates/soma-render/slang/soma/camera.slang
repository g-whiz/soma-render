import soma.tracer;

public struct PinholeCamera
{
    public float3 corner;
    public float3 right;
    public float3 down;
    public float2 clippingRange;
}

public Ray cameraRay(PinholeCamera camera, float2 filmPosition)
{
    float3 direction = camera.corner + filmPosition.x * camera.right + filmPosition.y * camera.down;
    float stretch = length(direction);

    Ray ray;
    ray.origin = float3(0.0);
    ray.direction = direction / stretch;
    ray.nearest = camera.clippingRange.x * stretch;
    ray.farthest = camera.clippingRange.y * stretch;
    return ray;
}

public struct Frame
{
    public PinholeCamera camera;
    public uint2 regionOffset;
    public uint2 regionSize;
    public uint imageWidth;

    public bool contains(uint2 pixel)
    {
        return all(pixel < regionSize);
    }

    public uint indexInRegion(uint2 pixel)
    {
        return pixel.y * regionSize.x + pixel.x;
    }

    public uint2 imagePixel(uint2 pixel)
    {
        return regionOffset + pixel;
    }

    public uint indexInImage(uint2 pixel)
    {
        uint2 position = imagePixel(pixel);
        return position.y * imageWidth + position.x;
    }
}
