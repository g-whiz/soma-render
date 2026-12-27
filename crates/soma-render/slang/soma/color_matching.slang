public struct Lobe
{
    public float height;
    public float centre;
    public float inverseWidthBelow;
    public float inverseWidthAbove;

    public float at(float wavelength)
    {
        float distance = wavelength - centre;
        distance *= distance < 0.0 ? inverseWidthBelow : inverseWidthAbove;
        return height * exp(-0.5 * distance * distance);
    }
}
