import React from 'react'

type InputProps = React.InputHTMLAttributes<HTMLInputElement>

export const Input: React.FC<InputProps> = ({ className = '', ...props }) => (
  <input
    className={`w-full rounded-lg border border-line bg-card px-3 py-2 text-text placeholder:text-muted focus:border-accent focus:outline-none ${className}`}
    {...props}
  />
)
