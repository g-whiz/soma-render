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
